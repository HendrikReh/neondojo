//! Overview / Checker Inspector sub-views:
//! 1. `CandidateTable` (10 dense columns + Best/Played/Preview badges + depth,
//!    `MoveExplanationView`, collapsible **Opening Book** supporting both
//!    BackgammonDB checker+cube and XG `.ob` pre-roll evaluations).
//! 2. `PositionComparison` (**Compare moves**: multi-engine
//!    alignment matrix with `|Δ|` sort toggle, rank delta badges, route preview).
//! 3. `DiceEquityView` (**6×6 Matrix** driven by `DiceTabState`: auto-start on
//!    missing, never auto-retry on failure, silent after explicit delete until
//!    manual recalculate, cell click projects hypothetical dice onto `BoardView`).
//! 4. `ObservedRollsView` (**Game / Match Rolls**: 21 unordered pair frequency
//!    bars with weight-1 doubles vs weight-2 non-doubles expected markers).

use super::candidate_data::{
    CandidatePreview, CheckerCandidate, board_key, build_candidate_compare_rows,
    candidate_notation, comparison_options, extract_candidates,
};
use super::state::{
    Action2Cb, ActionCb, CheckerSubTab, ClickCb, CompareEngineSlot, DiceDistributionSnapshot,
    DiceRollEntry, DiceTabState, EquityDisplayMode, same_roll,
};
use super::{AnalysisWorkspace, comparison_picker::comparison_picker};
use crate::i18n::current_locale;
use crate::review::move_explanation::MoveExplanationView;
use crate::theme::{
    FONT_SIZE_MICRO, FONT_SIZE_TABLE, NeonPalette, NeonTheme, NeonTypographyExt,
    tabular_nums_features,
};
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{ModalConfig, ModalSize, open_modal_dialog};
use crate::ui::table::{
    self,
    ColumnWidth::{Fill, Fixed},
};
use crate::ui::text_nav::{TextNavBar, TextNavDensity, TextNavItem};
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    base::StyledExt,
    component::{
        WindowExt,
        radio::{Radio, RadioGroup},
        tooltip::Tooltip,
    },
    div,
    prelude::FluentBuilder,
    px, relative,
};
use neondojo::{
    analysis_catalog::{AnalysisCatalogEntry, SelectedPositionAnalysis},
    api::MatchAnalysisEngine,
    cube_context::MatchEquityConversion,
    model::{DiceStats, Position},
    opening_book::{BookLookup, BookLookupStatus},
};
use neondojo_i18n::{
    I18n, Locale, Param, format_decimal, format_equity, format_equity_digits, format_percent,
    format_ply, localize_decision,
};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    rc::Rc,
};
use uuid::Uuid;

/// Callbacks wired from `AnalysisWorkspace` into the Overview / Checker pane.
#[derive(Clone)]
pub struct CheckerCallbacks {
    pub on_select_subtab: ActionCb<CheckerSubTab>,
    pub on_preview_candidate: ActionCb<String>,
    pub on_compare_preview: ActionCb<CandidatePreview>,
    pub on_recalculate_position: ClickCb,
    pub on_toggle_opening_book: ClickCb,
    pub on_toggle_compare_sort_delta: ActionCb<CompareEngineSlot>,
    pub on_toggle_compare_precision: ClickCb,
    pub on_select_equity_display: ActionCb<EquityDisplayMode>,
    pub on_toggle_hover_preview: ActionCb<bool>,
    pub on_hover_candidate: ActionCb<Option<String>>,
    pub on_retry_comparison: ClickCb,
    pub on_dice_cell_click: Action2Cb<[u8; 2], Option<String>>,
    pub on_dice_manual_retry: ClickCb,
    pub on_dice_recalculate_dialog: ClickCb,
    pub on_dice_delete: Action2Cb<Uuid, Uuid>,
    pub on_select_observed_scope: ActionCb<bool>,
    pub on_retry_observed_rolls: ClickCb,
}

type Facts = (
    neondojo::move_explanation::MoveExplanation,
    neondojo::checker_themes::Classification,
);

struct Prepared {
    id: Uuid,
    source: String,
    revision: i64,
    locale: Locale,
    candidates: Vec<CheckerCandidate>,
    labels: Vec<String>,
    boards: Vec<String>,
    played: String,
    width: Pixels,
    facts: RefCell<HashMap<String, Option<Facts>>>,
}

#[derive(Default)]
pub(super) struct CandidatePanel {
    recent: RefCell<VecDeque<Rc<Prepared>>>,
    order: RefCell<Vec<String>>,
    scroll: gpui_kit::UniformListScrollHandle,
    selected: RefCell<Option<(Uuid, usize)>>,
    reference: Option<CompareEngineSlot>,
    changes_only: bool,
    dice_metric: DiceMetric,
    detailed: bool,
    expanded: bool,
}

impl CandidatePanel {
    pub(super) fn routes(&self) -> Vec<String> {
        self.order.borrow().clone()
    }
    pub(super) fn reset(&self) {
        self.order.borrow_mut().clear();
        self.selected.borrow_mut().take();
    }
    fn prepare(
        &self,
        pos: &Position,
        result: Option<&SelectedPositionAnalysis>,
        revision: i64,
        locale: Locale,
        window: &Window,
    ) -> Rc<Prepared> {
        let mut recent = self.recent.borrow_mut();
        if let Some(result) = result
            && let Some(i) = recent.iter().position(|row| {
                row.id == pos.id
                    && row.source == result.analysis_id
                    && row.locale == locale
                    && row.revision == revision
            })
        {
            let item = recent.remove(i).unwrap();
            recent.push_front(item.clone());
            return item;
        }
        let candidates = result
            .map(|res| extract_candidates(res, pos.player, None))
            .unwrap_or_default();
        let played = board_key(pos, &pos.notation);
        let mut width = px(100.);
        let mut labels = Vec::new();
        let mut boards = Vec::new();
        for cand in &candidates {
            let label = candidate_notation(locale, pos, &cand.notation);
            let key = board_key(pos, cand.preview());
            let weight = if cand.rank() == 1 || key == played {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            };
            width = width.max(
                table_text_width(window, &label, FONT_SIZE_TABLE, weight).ceil()
                    + px(4.)
                    + table_text_width(
                        window,
                        cand.depth.as_deref().unwrap_or("—"),
                        FONT_SIZE_MICRO,
                        FontWeight::NORMAL,
                    )
                    .ceil(),
            );
            boards.push(key);
            labels.push(label);
        }
        let item = Rc::new(Prepared {
            id: pos.id,
            source: result.map(|r| r.analysis_id.clone()).unwrap_or_default(),
            locale,
            revision,
            candidates,
            labels,
            boards,
            played,
            width,
            facts: Default::default(),
        });
        if result.is_some() {
            recent.push_front(item.clone());
            recent.truncate(8);
        }
        item
    }
}

/// Snapshot of Overview / Checker sub-view state.
pub struct CheckerViewProps<'a> {
    pub(super) panel: &'a CandidatePanel,
    pub(super) revision: i64,
    pub(super) committed: Option<&'a CandidatePreview>,
    pub active_subtab: CheckerSubTab,
    pub card_action: Option<gpui_kit::AnyElement>,
    pub card_feedback: Option<&'a crate::i18n::UiText>,
    pub position: Option<&'a Position>,
    pub position_result: Option<&'a SelectedPositionAnalysis>,
    pub position_result_loading: bool,
    pub preview: Option<&'a CandidatePreview>,
    pub active_engine: MatchAnalysisEngine,
    pub opening_book: Option<&'a BookLookup>,
    pub opening_book_expanded: bool,
    pub opening_book_loading: bool,
    pub compare_slots: [&'a [CheckerCandidate]; CompareEngineSlot::COUNT],
    pub compare_slot_ids: [&'a Option<String>; CompareEngineSlot::COUNT],
    pub catalog_items: &'a [AnalysisCatalogEntry],
    pub catalog_selected: Option<&'a AnalysisCatalogEntry>,
    pub compare_sort_delta: Option<CompareEngineSlot>,
    pub compare_full_precision: bool,
    pub equity_display_mode: Option<EquityDisplayMode>,
    pub hover_preview_enabled: bool,
    pub checker_rollout_count: usize,
    pub latest_gap: Option<&'a neondojo::position_rollouts::GapSummary>,
    pub comparison_loading: bool,
    pub comparison_error: Option<&'a str>,
    pub dice_state: &'a DiceTabState,
    pub selected_dice_cell: Option<[u8; 2]>,
    pub observed_rolls: Option<&'a DiceStats>,
    pub observed_rolls_game_only: bool,
    pub has_current_game: bool,
    pub observed_rolls_error: Option<&'a str>,
    pub players: [SharedString; 2],
    pub callbacks: CheckerCallbacks,
    pub palette: NeonPalette,
}

/// Renders the Overview / Checker inspector panel with its 4 sub-tabs.
pub fn render_checker_inspector(
    mut props: CheckerViewProps<'_>,
    window: &mut Window,
    cx: &mut gpui_kit::Context<AnalysisWorkspace>,
) -> impl IntoElement {
    let p = props.palette;
    let locale = current_locale(cx);
    let sub_items = vec![
        TextNavItem::new(
            CheckerSubTab::Candidates.id(),
            I18n::t(locale, "app", "analysis.candidates"),
        )
        .element_id("checker-subtab-candidates"),
        TextNavItem::new(
            CheckerSubTab::Compare.id(),
            I18n::t(locale, "candidate", "compareMoves"),
        )
        .element_id("checker-subtab-compare"),
        TextNavItem::new(
            CheckerSubTab::Dice.id(),
            I18n::t(locale, "app", "analysis.diceEquity"),
        )
        .element_id("checker-subtab-dice"),
        TextNavItem::new(
            CheckerSubTab::Observed.id(),
            if props.observed_rolls_game_only {
                I18n::t(locale, "app", "analysis.observedGame")
            } else {
                I18n::t(locale, "app", "analysis.observed")
            },
        )
        .element_id("checker-subtab-observed"),
    ];

    let on_sub = props.callbacks.on_select_subtab.clone();
    let sub_nav = TextNavBar::new("analysis-checker-subtabs", sub_items)
        .active(Some(props.active_subtab.id()))
        .density(TextNavDensity::Compact)
        .palette(p)
        .on_select(move |id, w, cx| {
            if let Some(st) = CheckerSubTab::parse(id) {
                on_sub(st, w, cx);
            }
        });

    let body = match props.active_subtab {
        CheckerSubTab::Candidates => {
            let card_action = props.card_action.take();
            render_candidates_subtab(&props, card_action, window, cx).into_any_element()
        }
        CheckerSubTab::Compare => render_compare_subtab(&props, window, cx).into_any_element(),
        CheckerSubTab::Dice => render_dice_subtab(&props, cx).into_any_element(),
        CheckerSubTab::Observed => render_observed_rolls_subtab(&props, cx).into_any_element(),
    };

    div()
        .id("analysis-checker-inspector")
        .test_support()
        .v_flex()
        .flex_1()
        .w_full()
        .min_w_0()
        .h_full()
        .gap(px(10.0))
        .child(
            div()
                .pb(px(4.0))
                .border_b_1()
                .border_color(p.border)
                .child(sub_nav),
        )
        .child(body)
}

fn checker_rollout_button(
    props: &CheckerViewProps<'_>,
    pos: &Position,
    candidates: &[CheckerCandidate],
    locale: Locale,
) -> ActionButton {
    let mut ranked: Vec<_> = candidates.iter().collect();
    ranked.sort_by_key(|c| c.rank());
    let choices = ranked.into_iter().map(|c| c.preview().to_owned()).collect();
    let mut btn = super::rollouts::checker_button(
        pos,
        choices,
        props.callbacks.on_preview_candidate.clone(),
        locale,
    );
    if props.checker_rollout_count > 0 {
        btn = btn
            .label(I18n::format(
                locale,
                "rollouts",
                "savedCount",
                &[("count", Param::from(props.checker_rollout_count as i64))],
            ))
            .active(true);
    }
    btn
}

fn table_text_width(window: &Window, text: &str, size: f32, weight: FontWeight) -> Pixels {
    let mut style = window.text_style();
    style.font_weight = weight;
    style.font_features = tabular_nums_features();
    text.lines()
        .map(|line| {
            window
                .text_system()
                .shape_line(
                    line.to_owned().into(),
                    px(size),
                    &[style.to_run(line.len())],
                    None,
                )
                .width
        })
        .fold(px(0.), Pixels::max)
}

fn render_candidates_subtab(
    props: &CheckerViewProps<'_>,
    card_action: Option<gpui_kit::AnyElement>,
    window: &Window,
    cx: &mut gpui_kit::Context<AnalysisWorkspace>,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let p = props.palette;
    let on_recalc = props.callbacks.on_recalculate_position.clone();

    let Some(pos) = props.position else {
        return div()
            .id("candidates-empty-position")
            .test_support()
            .text_meta()
            .text_color(p.muted)
            .child(I18n::t(locale, "candidate", "selectMoveToCompare"))
            .into_any_element();
    };

    let prepared = props
        .panel
        .prepare(pos, props.position_result, props.revision, locale, window);
    let candidates = &prepared.candidates;
    let best = candidates.iter().find(|c| c.rank() == 1);
    let mixed_units = candidates
        .first()
        .is_some_and(|first| candidates.iter().any(|c| c.unit != first.unit));
    let played_key = &prepared.played;
    let conversion = (!mixed_units)
        .then(|| MatchEquityConversion::for_match_id(&pos.gnubg_match_id, pos.player))
        .flatten();
    let native_unit = candidates.first().map(|c| c.unit.as_str());
    let can_toggle_unit = conversion.is_some()
        && matches!(native_unit, Some("cubeful" | "normalized_cubeful" | "mwc"));
    let display_mode = if can_toggle_unit {
        props
            .equity_display_mode
            .unwrap_or(if native_unit == Some("mwc") {
                EquityDisplayMode::Mwc
            } else {
                EquityDisplayMode::Emg
            })
    } else if native_unit == Some("mwc") {
        EquityDisplayMode::Mwc
    } else {
        EquityDisplayMode::Emg
    };
    let converted_display = can_toggle_unit
        && ((display_mode == EquityDisplayMode::Mwc && native_unit != Some("mwc"))
            || (display_mode == EquityDisplayMode::Emg && native_unit == Some("mwc")));

    let raw_engine = props.position_result.map(|res| res.engine.clone());
    let caption_text = match props.position_result {
        Some(res) => {
            let clean = crate::review::clean_engine_label(&res.engine);
            let unit_text = candidates.first().map(|c| {
                if mixed_units {
                    I18n::t(locale, "candidate", "mixedUnits").to_string()
                } else if converted_display {
                    let target = if display_mode == EquityDisplayMode::Mwc {
                        "MWC"
                    } else {
                        I18n::t(locale, "candidate", "normalizedCubeful")
                    };
                    format!(
                        "{target} ({})",
                        I18n::t(locale, "cube-context", "convertedUnit")
                    )
                } else {
                    c.unit_label(locale).to_string()
                }
            });
            format!(
                "{clean}{}{}",
                res.depth
                    .as_deref()
                    .map(|d| format!(" · {d}"))
                    .unwrap_or_default(),
                unit_text.map(|u| format!(" · {u}")).unwrap_or_default()
            )
        }
        None if props.position_result_loading => {
            I18n::t(locale, "analysis-catalog", "loading").to_string()
        }
        None => I18n::t(locale, "analysis-catalog", "missing").to_string(),
    };

    let on_unit = props.callbacks.on_select_equity_display.clone();
    let on_hover_toggle = props.callbacks.on_toggle_hover_preview.clone();
    let hover_enabled = props.hover_preview_enabled;
    let caption_el = div()
        .id("candidates-engine-caption")
        .test_support()
        .text_meta()
        .text_color(p.muted)
        .truncate()
        .when_some(
            raw_engine.filter(|raw| crate::review::clean_engine_label(raw) != raw.trim()),
            |el, raw| el.tooltip(move |w, cx| Tooltip::new(raw.clone()).build(w, cx)),
        )
        .child(caption_text);

    let header = div()
        .id("candidates-action-bar")
        .test_support()
        .h_flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .child(caption_el)
        .child(
            div()
                .h_flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.0))
                .when(can_toggle_unit, |el| {
                    let on_emg = on_unit.clone();
                    let on_mwc = on_unit.clone();
                    el.child(
                        div()
                            .id("candidates-unit-toggle")
                            .test_support()
                            .h_flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                ActionButton::new("candidates-unit-emg")
                                    .label("EMG")
                                    .tooltip(I18n::t(locale, "candidate", "emgHint"))
                                    .active(display_mode == EquityDisplayMode::Emg)
                                    .palette(p)
                                    .on_click(move |_, w, cx| {
                                        on_emg(EquityDisplayMode::Emg, w, cx)
                                    }),
                            )
                            .child(
                                ActionButton::new("candidates-unit-mwc")
                                    .label("MWC")
                                    .tooltip(I18n::t(locale, "candidate", "mwcHint"))
                                    .active(display_mode == EquityDisplayMode::Mwc)
                                    .palette(p)
                                    .on_click(move |_, w, cx| {
                                        on_mwc(EquityDisplayMode::Mwc, w, cx)
                                    }),
                            ),
                    )
                })
                .when(!candidates.is_empty(), |el| {
                    let hover_cb = on_hover_toggle.clone();
                    el.child(
                        ActionButton::new("candidates-hover-preview-btn")
                            .label(I18n::t(locale, "candidate", "hoverPreview"))
                            .tooltip(I18n::t(locale, "candidate", "hoverPreviewHint"))
                            .active(hover_enabled)
                            .palette(p)
                            .on_click(move |_, w, cx| hover_cb(!hover_enabled, w, cx)),
                    )
                    .child(checker_rollout_button(props, pos, candidates, locale))
                })
                .when_some(
                    card_action.filter(|_| !candidates.is_empty()),
                    |el, button| el.child(button),
                )
                .child(
                    ActionButton::new("recalculate-position-btn")
                        .label(I18n::t(locale, "app", "analysis.recalculate"))
                        .icon(ActionIconName::Refresh)
                        .palette(p)
                        .on_click(move |ev, w, cx| on_recalc(ev, w, cx)),
                ),
        );

    let summary = best.map(|best| {
        let played = prepared
            .boards
            .iter()
            .position(|k| k == played_key)
            .map(|i| &candidates[i]);
        let switch = |id, label: &'static str, route: &str, rank: Option<i32>| {
            let cb = props.callbacks.on_preview_candidate.clone();
            let route = route.to_owned();
            let rank = rank.map(|v| format!(" #{v}")).unwrap_or_default();
            ActionButton::new(id)
                .label(format!(
                    "{}{rank} · {}",
                    I18n::t(locale, "candidate", label),
                    candidate_notation(locale, pos, &route)
                ))
                .tooltip(I18n::t(locale, "candidate", "switchPlay"))
                .active(
                    props
                        .preview
                        .map_or(label == "played", |c| c.route == route),
                )
                .palette(p)
                .on_click(move |_, w, cx| cb(route.clone(), w, cx))
        };
        let mut changes = Vec::new();
        if let Some(played) = played {
            if let Some(loss) = played.loss(Some(best)) {
                changes.push(format!(
                    "{} {} {}",
                    I18n::t(locale, "candidate", "loss"),
                    played.difference_text(locale, Some(loss), 3, false),
                    if played.unit == "mwc" {
                        ""
                    } else {
                        played.unit_label(locale)
                    }
                ));
            }
            if let Some((a, b)) = played.explanation_chances().zip(best.explanation_chances()) {
                for (i, key) in [(0, "winRate"), (4, "gammonRisk")] {
                    changes.push(format!(
                        "{} {} → {} ({})",
                        I18n::t(locale, "candidate", key),
                        format_percent(locale, a[i], 1),
                        format_percent(locale, b[i], 1),
                        I18n::format(
                            locale,
                            "candidate",
                            "percentagePoints",
                            &[(
                                "value",
                                neondojo_i18n::format_signed_decimal(
                                    locale,
                                    (b[i] - a[i]) * 100.,
                                    1,
                                    1
                                )
                                .into()
                            )]
                        )
                    ));
                }
            }
        }
        if props.checker_rollout_count == 0
            && candidates.iter().find(|c| c.rank() == 2).is_some_and(|c| {
                matches!(c.unit.as_str(), "normalized_cubeful" | "cubeful")
                    && c.loss(Some(best)).is_some_and(|gap| gap <= 0.010)
            })
        {
            changes.push(I18n::t(locale, "candidate", "closeRollout").to_string());
        }
        div()
            .v_flex()
            .gap(px(4.))
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .child(switch(
                        "pin-played",
                        "played",
                        &pos.notation,
                        played.map(|c| c.rank()),
                    ))
                    .child(switch("pin-best", "best", best.preview(), Some(1)))
                    .child(
                        ActionButton::new("candidate-probabilities")
                            .palette(p)
                            .active(props.panel.detailed)
                            .label(I18n::t(locale, "candidate", "probabilities"))
                            .on_click(cx.listener(|ws, _, _, cx| {
                                ws.candidate_panel.detailed = !ws.candidate_panel.detailed;
                                cx.notify();
                            })),
                    )
                    .when(candidates.len() > 5, |el| {
                        el.child(
                            ActionButton::new("candidate-more")
                                .palette(p)
                                .label(format!(
                                    "{} · {}",
                                    I18n::t(
                                        locale,
                                        "candidate",
                                        if props.panel.expanded {
                                            "lessRows"
                                        } else {
                                            "moreRows"
                                        }
                                    ),
                                    candidates.len()
                                ))
                                .on_click(cx.listener(|ws, _, _, cx| {
                                    ws.candidate_panel.expanded = !ws.candidate_panel.expanded;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(!changes.is_empty(), |el| {
                el.child(
                    div()
                        .text_meta()
                        .text_color(p.text)
                        .child(changes.join("   ·   ")),
                )
            })
    });
    let table = if candidates.is_empty() {
        div()
            .id("candidates-unavailable-msg")
            .test_support()
            .p(px(12.0))
            .rounded(px(6.0))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .text_meta()
            .text_color(p.muted)
            .child(if props.position_result_loading {
                I18n::t(locale, "analysis-catalog", "loading")
            } else {
                I18n::t(locale, "candidate", "noCandidates")
            })
            .into_any_element()
    } else {
        let thresholds = cx
            .try_global::<crate::app_context::AnalysisThresholds>()
            .copied()
            .unwrap_or_default()
            .0;
        let move_gap = px(4.);
        let move_width = prepared.width;
        let detailed = props.panel.detailed;
        let columns = if detailed { 11 } else { 5 };
        let layout = table::Layout::new("analysis-candidate-table", cx);
        let widths = layout.widths([
            Fixed(22.),
            Fill(move_width.into()),
            Fixed(78.),
            Fixed(60.),
            Fixed(58.),
            Fixed(42.),
            Fixed(40.),
            Fixed(38.),
            Fixed(42.),
            Fixed(40.),
            Fixed(38.),
        ]);
        let headings = [
            "#",
            I18n::t(locale, "app", "common.move"),
            I18n::t(locale, "candidate", "status"),
            I18n::t(locale, "app", "common.equity"),
            I18n::t(locale, "candidate", "loss"),
            "W",
            "WG",
            "WBG",
            "L",
            "LG",
            "LBG",
        ];
        let mut container = table::sized(
            "analysis-candidate-table",
            p,
            widths.iter().copied().take(columns),
            4.,
        )
        .child(
            table::header("headings", p).gap(px(4.)).children(
                headings
                    .into_iter()
                    .take(columns)
                    .enumerate()
                    .map(|(i, label)| {
                        widths[i].apply(if i >= 3 {
                            layout.heading_end(i, label, p)
                        } else {
                            layout.heading(i, label, p)
                        })
                    }),
            ),
        );

        let order = layout.sorted(0..candidates.len(), |&i, col| {
            use table::SortKey as Key;
            let cand = &candidates[i];
            match col {
                0 => Key::number(cand.rank()),
                1 => Key::text(&prepared.labels[i]),
                2 => Key::number(
                    i32::from(cand.rank() == 1) * 2 + i32::from(&prepared.boards[i] == played_key),
                ),
                3 => Key::equity(&cand.unit, cand.equity),
                4 => Key::optional(cand.loss(best)),
                5..=10 => Key::optional(cand.outcomes()[col - 5]),
                _ => Key::Missing,
            }
        });
        let index = props
            .committed
            .and_then(|candidate| {
                order
                    .iter()
                    .position(|&i| candidates[i].preview() == candidate.route)
            })
            .unwrap_or(0);
        let mut previous = props.panel.selected.borrow_mut();
        if *previous != Some((pos.id, index)) {
            props
                .panel
                .scroll
                .scroll_to_item(index, gpui_kit::ScrollStrategy::Nearest);
            *previous = Some((pos.id, index));
        }
        *props.panel.order.borrow_mut() = order
            .iter()
            .map(|&i| candidates[i].preview().to_owned())
            .collect();
        let step_tip_suffix = I18n::t(locale, "candidate", "stepShortcutHint");
        let preview = props.preview.cloned();
        let callbacks = props.callbacks.clone();
        let data = prepared.clone();
        let row_height = if candidates.iter().any(|c| c.rollout.is_some()) {
            58.
        } else {
            38.
        };
        let height = row_height
            * candidates
                .len()
                .min(if props.panel.expanded { 14 } else { 5 }) as f32;
        let best_index = candidates.iter().position(|c| c.rank() == 1);
        let list = gpui_kit::uniform_list("candidate-rows", order.len(), move |range, _, _| {
            range
                .map(|ix| {
                    let i = order[ix];
                    let cand = &data.candidates[i];
                    let best = best_index.map(|j| &data.candidates[j]);
                    let notation = data.labels[i].clone();
                    let depth = cand.depth.as_deref().unwrap_or("—");
                    let is_played = data.boards[i] == data.played;
                    let weight = if cand.rank() == 1 || is_played {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    };
                    let loss = cand.loss(best);
                    let is_best = cand.rank() == 1;
                    let is_preview = preview
                        .as_ref()
                        .is_some_and(|p| p.route.eq_ignore_ascii_case(cand.preview()));
                    let notation_click = cand.preview().to_owned();
                    let notation_hover = notation_click.clone();
                    let raw_path = format!("{notation_click} · {step_tip_suffix}");
                    let on_preview = callbacks.on_preview_candidate.clone();
                    let on_hover = callbacks.on_hover_candidate.clone();
                    let rollout_button = cand.rollout.map(|(id, slot)| {
                        super::rollouts::imported_button(id, Some(slot), notation.clone(), locale)
                    });

                    let outcomes = cand.outcomes();
                    let prob_cell = |idx: usize| -> String {
                        outcomes[idx]
                            .map(|v| format_percent(locale, v, 1))
                            .unwrap_or_else(|| "—".to_string())
                    };
                    let win_frac = outcomes[0].map(|w| w.clamp(0.0, 1.0) as f32);

                    let equity_display = if converted_display
                        && let (Some(eq), Some(conv)) = (cand.equity, conversion)
                    {
                        match display_mode {
                            EquityDisplayMode::Mwc => {
                                format_percent(locale, conv.emg_to_mwc(eq), 2)
                            }
                            EquityDisplayMode::Emg => {
                                format_equity_digits(locale, conv.mwc_to_emg(eq), 3)
                            }
                        }
                    } else {
                        cand.equity_text(locale, 3)
                    };

                    let loss_display =
                        if converted_display && let (Some(l), Some(conv)) = (loss, conversion) {
                            match display_mode {
                                EquityDisplayMode::Mwc => {
                                    let pp = conv.delta_emg_to_mwc(l) * 100.0;
                                    let num = if l > 0.0005 {
                                        format!("-{}", format_decimal(locale, pp, 2, 2))
                                    } else {
                                        format_decimal(locale, 0.0, 2, 2)
                                    };
                                    I18n::format(
                                        locale,
                                        "candidate",
                                        "percentagePoints",
                                        &[("value", num.into())],
                                    )
                                }
                                EquityDisplayMode::Emg => {
                                    let emg_l = conv.delta_mwc_to_emg(l);
                                    if emg_l > 0.0005 {
                                        format!("-{}", format_decimal(locale, emg_l, 3, 3))
                                    } else {
                                        format_decimal(locale, 0.0, 3, 3)
                                    }
                                }
                            }
                        } else if let Some(l) = loss {
                            if l > 0.0005 {
                                format!("-{}", cand.difference_text(locale, Some(l), 3, false))
                            } else {
                                cand.difference_text(locale, Some(0.0), 3, false)
                            }
                        } else {
                            "—".to_string()
                        };

                    let grade = loss
                        .and_then(|loss| match cand.unit.as_str() {
                            "mwc" => conversion.map(|conv| conv.delta_mwc_to_emg(loss)),
                            "cubeful" | "normalized_cubeful" => Some(loss),
                            _ => None,
                        })
                        .map(|loss| thresholds.classify(loss))
                        .unwrap_or(neondojo::model::MoveSeverity::None);
                    let style = crate::review::severity::SeverityStyle::resolve(grade, &p);
                    let (loss_bg, loss_fg) = (style.is_error().then_some(style.bg), style.fg);

                    table::row(
                        SharedString::from(format!(
                            "candidate-row-{}-{}",
                            cand.rank(),
                            cand.preview()
                        )),
                        ix + 2,
                        p,
                    )
                    .h(px(row_height))
                    .gap(px(4.))
                    .bg(if is_preview {
                        p.selected_row_bg()
                    } else if is_played {
                        p.surface_alt.into()
                    } else {
                        p.surface.into()
                    })
                    .cursor_pointer()
                    .on_hover(move |&hovered, w, cx| {
                        if hover_enabled {
                            on_hover(hovered.then(|| notation_hover.clone()), w, cx);
                        }
                    })
                    .on_click(move |_, w, cx| on_preview(notation_click.clone(), w, cx))
                    .child(
                        widths[0]
                            .apply(table::cell(1))
                            .text_color(p.muted)
                            .child(cand.rank().to_string()),
                    )
                    .child(
                        widths[1]
                            .apply(table::cell(2))
                            .v_flex()
                            .gap(px(2.0))
                            .min_w_0()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap(move_gap)
                                    .flex_wrap()
                                    .child(
                                        div()
                                            .h_flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .gap(move_gap)
                                            .whitespace_nowrap()
                                            .child(
                                                div()
                                                    .font_weight(weight)
                                                    .text_color(p.text)
                                                    .id(SharedString::from(format!(
                                                        "candidate-move-{ix}"
                                                    )))
                                                    .test_support()
                                                    .tooltip(move |w, cx| {
                                                        Tooltip::new(raw_path.clone()).build(w, cx)
                                                    })
                                                    .child(notation),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "candidate-depth-{ix}"
                                                    )))
                                                    .test_support()
                                                    .text_micro()
                                                    .text_color(p.muted)
                                                    .child(depth.to_owned()),
                                            ),
                                    )
                                    .when_some(rollout_button, |el, button| el.child(button)),
                            )
                            .when_some(win_frac, |el, wf| {
                                el.child(
                                    div()
                                        .w_full()
                                        .max_w(px(140.0))
                                        .h(px(3.0))
                                        .rounded(px(2.0))
                                        .bg(p.danger_bg)
                                        .overflow_hidden()
                                        .child(div().h_full().w(relative(wf)).bg(p.success_text)),
                                )
                            }),
                    )
                    .child(
                        widths[2]
                            .apply(table::cell(3))
                            .h_flex()
                            .flex_wrap()
                            .gap(px(2.0))
                            .when(is_best, |el| {
                                el.child(
                                    div()
                                        .px(px(4.0))
                                        .rounded(px(3.0))
                                        .border_1()
                                        .border_color(p.success_border)
                                        .bg(p.success_bg)
                                        .text_micro()
                                        .text_color(p.success_text)
                                        .child(I18n::t(locale, "candidate", "best")),
                                )
                            })
                            .when(is_played, |el| {
                                el.child(
                                    div()
                                        .px(px(4.0))
                                        .rounded(px(3.0))
                                        .bg(p.selected)
                                        .text_micro()
                                        .text_color(p.accent)
                                        .child(I18n::t(locale, "candidate", "played")),
                                )
                            })
                            .when(is_preview, |el| {
                                el.child(
                                    div()
                                        .px(px(4.0))
                                        .rounded(px(3.0))
                                        .bg(p.accent)
                                        .text_micro()
                                        .text_color(p.accent_text)
                                        .child(I18n::t(locale, "candidate", "preview")),
                                )
                            }),
                    )
                    .child(
                        widths[3]
                            .apply(gpui_kit::base::TableCell::new(
                                SharedString::from(format!("candidate-equity-{ix}")),
                                4,
                            ))
                            .text_right()
                            .text_color(p.text)
                            .v_flex()
                            .child(equity_display)
                            .when(mixed_units, |el| {
                                el.child(div().text_micro().child(cand.unit_label(locale)))
                            }),
                    )
                    .child(
                        widths[4]
                            .apply(gpui_kit::base::TableCell::new(
                                SharedString::from(format!("candidate-loss-{ix}")),
                                5,
                            ))
                            .h_flex()
                            .justify_end()
                            .child(
                                div()
                                    .px(px(if loss_bg.is_some() { 4.0 } else { 0.0 }))
                                    .py(px(if loss_bg.is_some() { 1.0 } else { 0.0 }))
                                    .rounded(px(3.0))
                                    .when_some(loss_bg, |el, bg| el.bg(bg))
                                    .text_color(loss_fg)
                                    .child(loss_display),
                            ),
                    )
                    .children((0..columns - 5).map(|idx| {
                        widths[5 + idx]
                            .apply(table::cell(6 + idx))
                            .text_right()
                            .text_color(if idx % 3 == 0 { p.text } else { p.muted })
                            .child(prob_cell(idx))
                    }))
                    .into_any_element()
                })
                .collect()
        })
        .h(px(height))
        .w_full()
        .track_scroll(&props.panel.scroll);
        container = container.child(list);
        table::scroll("candidate-scroll", container).into_any_element()
    };

    // Synchronous MoveExplanationView + Checker Themes / Coach's Notes comparing best vs played/previewed play
    let explanation_view = best.and_then(|best| {
        let compare_notation = props
            .preview
            .map_or(pos.notation.as_str(), |p| p.route.as_str());
        let key = if props.preview.is_none() {
            prepared.played.clone()
        } else {
            candidates
                .iter()
                .position(|c| c.preview() == compare_notation)
                .map(|i| prepared.boards[i].clone())
                .unwrap_or_else(|| board_key(pos, compare_notation))
        };
        let i = prepared.boards.iter().position(|v| v == &key);
        let mut facts = prepared.facts.borrow_mut();
        let (expl, classification) = facts
            .entry(key)
            .or_insert_with(|| {
                neondojo::checker_themes::compare(
                    pos.board.as_slice().try_into().ok()?,
                    pos.player,
                    pos.dice.as_slice().try_into().ok()?,
                    best.preview(),
                    compare_notation,
                )
            })
            .as_ref()?;
        let best_chances = best.explanation_chances();
        let played_chances = i.and_then(|i| candidates[i].explanation_chances());
        Some(
            MoveExplanationView::from_explanation(
                "analysis-move-explanation",
                best.notation.clone(),
                compare_notation.to_string(),
                expl,
                best_chances,
                played_chances,
            )
            .classification(Some(classification.clone()))
            .palette(p),
        )
    });

    // Collapsible Opening Book section (BackgammonDB + XG .ob)
    let opening_book_section = render_opening_book_section(
        props.opening_book,
        props.opening_book_expanded,
        props.opening_book_loading,
        &props.callbacks,
        p,
        cx,
    );

    div()
        .v_flex()
        .w_full()
        .min_w_0()
        .gap(px(10.0))
        .child(header)
        .when_some(props.card_feedback, |el, feedback| {
            el.child(
                div()
                    .id("candidate-card-feedback")
                    .test_support()
                    .text_meta()
                    .text_color(p.text)
                    .child(feedback.resolve(cx)),
            )
        })
        .when_some(summary, |el, summary| el.child(summary))
        .child(table)
        .when_some(explanation_view, |el, ev| el.child(ev))
        .child(opening_book_section)
        .into_any_element()
}

fn render_opening_book_section(
    lookup: Option<&BookLookup>,
    expanded: bool,
    loading: bool,
    callbacks: &CheckerCallbacks,
    p: NeonPalette,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let on_toggle = callbacks.on_toggle_opening_book.clone();
    let status = lookup.map(BookLookup::status);
    let status_label = match status {
        Some(BookLookupStatus::Ready) => I18n::t(locale, "position-browser", "ready"),
        Some(BookLookupStatus::NoEntry) => I18n::t(locale, "analysis-source", "noBookEntry"),
        Some(BookLookupStatus::Off) => I18n::t(locale, "analysis-source", "off"),
        Some(BookLookupStatus::Unavailable) => I18n::t(locale, "analysis-source", "unavailable"),
        None if loading => I18n::t(locale, "analysis-source", "loading"),
        None => "—",
    };
    let book_label = I18n::t(locale, "analysis-source", "book");

    let mut box_el = div()
        .id("analysis-opening-book-section")
        .test_support()
        .v_flex()
        .rounded(px(6.0))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .child(
            gpui_kit::base::Button::new("analysis-opening-book-toggle")
                .aria_expanded(expanded)
                .accessibility_label(format!("{book_label}. {status_label}"))
                .h_flex()
                .items_center()
                .justify_between()
                .px(px(10.0))
                .py(px(7.0))
                .cursor_pointer()
                .on_click(move |ev, w, cx| on_toggle(ev, w, cx))
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(book_label),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().text_micro().text_color(p.muted).child(status_label))
                        .child(div().text_micro().text_color(p.accent).child(if expanded {
                            "▾"
                        } else {
                            "▸"
                        })),
                ),
        )
        .when(status == Some(BookLookupStatus::Unavailable), |section| {
            section.child(
                div().px(px(10.0)).pb(px(7.0)).child(
                    ActionButton::new("analysis-manage-opening-books")
                        .compact()
                        .icon(ActionIconName::Open)
                        .label(I18n::t(locale, "settings", "manageBooks"))
                        .palette(p)
                        .on_click(|_, window, cx| {
                            let facade = cx
                                .try_global::<crate::app_context::DesktopAppContext>()
                                .and_then(|app| app.facade());
                            crate::settings::analysis::open_opening_book_dialog(
                                window, cx, facade, None,
                            );
                        }),
                ),
            )
        });

    if !expanded {
        return box_el;
    }

    let content = match lookup {
        None if loading => div()
            .p(px(10.0))
            .text_meta()
            .text_color(p.muted)
            .child(I18n::t(locale, "analysis-source", "loading"))
            .into_any_element(),
        None => div()
            .p(px(10.0))
            .text_meta()
            .text_color(p.muted)
            .child(I18n::t(locale, "analysis-source", "noBook"))
            .into_any_element(),
        Some(book) => {
            let mut body = div()
                .v_flex()
                .gap(px(8.0))
                .p(px(10.0))
                .border_t_1()
                .border_color(p.border);

            if !book.hit {
                body = body.child(div().text_meta().text_color(p.muted).child(
                    if status == Some(BookLookupStatus::Off) {
                        I18n::t(locale, "analysis-source", "bookOff").to_string()
                    } else {
                        book.reason.clone().unwrap_or_else(|| {
                            I18n::t(locale, "analysis-source", "noBook").to_string()
                        })
                    },
                ));
            }

            if let Some(prov) = &book.provenance {
                body = body.child(div().text_micro().text_color(p.muted).child(format!(
                    "{} · {} ({}) · {}",
                    prov.provider, prov.engine, prov.evaluation_kind, prov.context
                )));
            }

            if let Some(checker) = &book.checker {
                let best_eq = checker.candidates.first().map(|c| c.equity).unwrap_or(0.0);
                let layout = table::Layout::new("book-checker-candidates", cx);
                let columns = layout.columns([
                    (Fill(90.), I18n::t(locale, "app", "common.move")),
                    (Fixed(118.), I18n::t(locale, "app", "common.equity")),
                ]);
                let cell = table::cells(&columns);
                let rows = layout.sorted(
                    checker.candidates.iter().take(8).enumerate(),
                    |(_, candidate), col| match col {
                        0 => table::SortKey::text(&candidate.notation),
                        _ => table::SortKey::number(candidate.equity),
                    },
                );
                body = body.child(table::scroll(
                    "book-checker-scroll",
                    table::sized(
                        "book-checker-candidates",
                        p,
                        columns.map(|(width, _)| width),
                        6.,
                    )
                    .child(layout.aligned_text_header("headings", p, &columns, |i| i == 1))
                    .accessibility_label(I18n::t(locale, "analysis-source", "book"))
                    .children(rows.into_iter().enumerate().map(|(row, (i, c))| {
                        let loss = (best_eq - c.equity).max(0.0);
                        let notation = c.notation.clone();
                        let on_prev = callbacks.on_preview_candidate.clone();
                        table::row(SharedString::from(format!("book-cand-{i}")), row + 2, p)
                            .justify_between()
                            .bg(p.surface_alt)
                            .cursor_pointer()
                            .text_table()
                            .tabular_nums()
                            .on_click(move |_, w, cx| on_prev(notation.clone(), w, cx))
                            .child(cell(1).child(format!("{}. {}", c.rank, c.notation)))
                            .child(cell(2).text_right().child(format!(
                                "{} (Δ -{})",
                                format_equity(locale, c.equity),
                                format_decimal(locale, loss, 3, 3)
                            )))
                    })),
                ));
            }

            if let Some(cube) = &book.cube {
                body = body.child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .px(px(6.0))
                        .py(px(4.0))
                        .rounded(px(4.0))
                        .bg(p.surface_alt)
                        .text_meta()
                        .tabular_nums()
                        .child(format!(
                            "{}: {}",
                            I18n::t(locale, "analysis-source", "cube"),
                            localize_decision(locale, &cube.verdict)
                        ))
                        .child(format!(
                            "ND {} · DT {} · DP {}",
                            format_equity(locale, cube.equities.no_double),
                            format_equity(locale, cube.equities.double_take),
                            format_equity(locale, cube.equities.double_pass),
                        )),
                );
            }

            if let Some(xg) = &book.xg_position {
                let layout = table::Layout::new("book-xg-evaluations", cx);
                let columns = layout.columns([
                    (Fill(105.), I18n::t(locale, "decision-search", "source")),
                    (Fixed(76.), I18n::t(locale, "app", "common.equity")),
                ]);
                let cell = table::cells(&columns);
                let rows = layout.sorted(&xg.evaluations, |evaluation, col| match col {
                    0 => table::SortKey::text(&evaluation.engine),
                    _ => table::SortKey::number(evaluation.equity),
                });
                let grid = table::sized(
                    "book-xg-evaluations",
                    p,
                    columns.map(|(width, _)| width),
                    6.,
                )
                .child(layout.aligned_text_header("headings", p, &columns, |i| i == 1));
                body = body
                    .child(
                        div().v_flex().gap(px(4.0)).child(
                            div()
                                .text_micro()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.muted)
                                .child(format!(
                                    "{} ({})",
                                    I18n::t(locale, "analysis-source", "xgPosition"),
                                    xg.book_version
                                )),
                        ),
                    )
                    .child(table::scroll(
                        "book-xg-scroll",
                        grid.children(rows.into_iter().enumerate().map(|(i, ev)| {
                            let author = if ev.source_author.trim().is_empty() {
                                I18n::t(locale, "analysis-source", "authorUnknown")
                            } else {
                                ev.source_author.as_str()
                            };
                            let rollout_info = ev
                                .rollout
                                .as_ref()
                                .map(|r| {
                                    format!(
                                        " · {}",
                                        I18n::format(
                                            locale,
                                            "analysis-source",
                                            "rolloutGames",
                                            &[("count", Param::from(r.games))]
                                        )
                                    )
                                })
                                .unwrap_or_default();
                            table::row(("evaluation", i), i + 2, p)
                                .justify_between()
                                .bg(p.surface_alt)
                                .text_micro()
                                .tabular_nums()
                                .child(cell(1).child(format!(
                                    "{} {} · {author}{rollout_info}",
                                    ev.engine, ev.depth
                                )))
                                .child(cell(2).text_right().child(format_equity(locale, ev.equity)))
                        })),
                    ));
            }

            body.into_any_element()
        }
    };

    box_el = box_el.child(content);
    box_el
}

// ── Compare Moves Matrix ─────────────────────────────────────────────────────

fn render_compare_subtab(
    props: &CheckerViewProps<'_>,
    window: &mut Window,
    cx: &mut gpui_kit::Context<AnalysisWorkspace>,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let p = props.palette;

    let Some(pos) = props.position else {
        return div()
            .text_meta()
            .text_color(p.muted)
            .child(I18n::t(locale, "candidate", "selectMoveToCompare"))
            .into_any_element();
    };

    let layout = table::Layout::new("analysis-compare-matrix", cx);
    let delta_sort = props.compare_sort_delta.filter(|_| layout.sort().is_none());
    let populated = |slot: &CompareEngineSlot| !props.compare_slots[*slot as usize].is_empty();
    let loaded: Vec<_> = CompareEngineSlot::ALL
        .into_iter()
        .filter(populated)
        .collect();
    let reference = props
        .panel
        .reference
        .filter(populated)
        .or_else(|| loaded.first().copied())
        .unwrap_or(CompareEngineSlot::Xg);
    let mut rows = build_candidate_compare_rows(pos, props.compare_slots, None);
    for row in &mut rows {
        row.reference = reference as usize;
    }
    let rank_of = |slot: CompareEngineSlot, c: &CheckerCandidate| match slot {
        CompareEngineSlot::Xg => c.xg_equity_rank,
        _ => Some(c.rank),
    };
    let top = |slot: CompareEngineSlot| {
        props.compare_slots[slot as usize]
            .iter()
            .find(|c| rank_of(slot, c) == Some(1))
    };
    let compatible = loaded.len() > 1
        && loaded.iter().all(|&slot| {
            let Some((a, b)) = top(slot).zip(top(reference)) else {
                return false;
            };
            a.delta(b).is_some()
        });
    let unanimous = compatible
        && rows.iter().any(|row| {
            loaded
                .iter()
                .all(|&slot| row.slots[slot as usize].is_some_and(|c| rank_of(slot, c) == Some(1)))
        });
    let filtered = props.panel.changes_only && loaded.len() > 1;
    if filtered {
        rows.retain(|row| {
            let mut ranks = loaded
                .iter()
                .filter_map(|&slot| rank_of(slot, row.slots[slot as usize]?));
            ranks
                .next()
                .is_some_and(|first| ranks.any(|rank| first != rank))
        });
    }
    super::candidate_data::sort_by_delta(&mut rows, delta_sort.filter(|&slot| slot != reference));

    let slot_options: [Vec<&AnalysisCatalogEntry>; CompareEngineSlot::COUNT] =
        CompareEngineSlot::ALL
            .map(|slot| comparison_options(props.catalog_items, props.catalog_selected, pos, slot));

    // Dynamically include every engine that has saved analyses (or loaded candidates) on this match.
    let mut visible_slots: Vec<CompareEngineSlot> = CompareEngineSlot::ALL
        .into_iter()
        .filter(|&slot| {
            let si = slot as usize;
            !slot_options[si].is_empty() || !props.compare_slots[si].is_empty()
        })
        .collect();
    if visible_slots.is_empty() {
        visible_slots.extend([
            CompareEngineSlot::Xg,
            CompareEngineSlot::Gnubg,
            CompareEngineSlot::NeonGammon,
        ]);
    }

    let slot_picker_ids: [&'static str; CompareEngineSlot::COUNT] = [
        "compare-slot-pick-0",
        "compare-slot-pick-1",
        "compare-slot-pick-2",
        "compare-slot-pick-3",
        "compare-slot-pick-4",
        "compare-slot-pick-5",
    ];
    let digits = if props.compare_full_precision { 6 } else { 3 };
    let on_precision = props.callbacks.on_toggle_compare_precision.clone();

    let toolbar = div()
        .h_flex()
        .flex_wrap()
        .items_end()
        .gap(px(6.0))
        .children(visible_slots.iter().copied().map(|slot| {
            let si = slot as usize;
            let matching = &slot_options[si];
            let selected = props.compare_slot_ids[si]
                .as_deref()
                .and_then(|id| matching.iter().find(|e| e.id == id))
                .or_else(|| matching.first());
            comparison_picker(
                slot_picker_ids[si],
                slot.label(),
                matching,
                selected.map(|entry| entry.id.as_str()),
                move |ws, id, w, cx| {
                    ws.compare_slot_ids[si] = Some(id);
                    ws.preview.reset();
                    ws.sync_board(cx);
                    ws.load_visible_comparison(w, cx);
                    cx.notify();
                },
                window,
                cx,
            )
        }))
        .child(
            ActionButton::new("compare-precision-toggle")
                .label(if props.compare_full_precision {
                    I18n::t(locale, "candidate", "precision6")
                } else {
                    I18n::t(locale, "candidate", "precision3")
                })
                .tooltip(I18n::t(locale, "candidate", "precisionTooltip"))
                .active(props.compare_full_precision)
                .palette(p)
                .on_click(move |ev, w, cx| on_precision(ev, w, cx)),
        );

    let defaults = props
        .position_result
        .map(|r| extract_candidates(r, pos.player, None))
        .unwrap_or_default();
    let toolbar = toolbar
        .child(checker_rollout_button(props, pos, &defaults, locale))
        .when_some(props.latest_gap, |el, summary| {
            let interval = match summary.interval {
                Some([lo, hi]) => format!(
                    "{} [{}, {}] {}",
                    I18n::t(locale, "rollouts", "gapInterval"),
                    format_equity(locale, lo),
                    format_equity(locale, hi),
                    if lo <= 0. && hi >= 0. {
                        I18n::t(locale, "rollouts", "tooClose")
                    } else {
                        ""
                    }
                ),
                None => I18n::t(locale, "rollouts", "noInterval").to_owned(),
            };
            el.child(div().text_meta().text_color(p.text).child(format!(
                "{} · {} · {} − {} · {} {} · {}",
                I18n::t(locale, "candidate", "recentGap"),
                summary.engine,
                summary.lines[0],
                summary.lines[1],
                format_equity(locale, summary.gap),
                I18n::t(locale, "rollouts", &summary.unit),
                interval
            )))
        })
        .when(loaded.len() > 1, |el| {
            el.child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .items_center()
                    .child(
                        div()
                            .text_meta()
                            .child(I18n::t(locale, "candidate", "baseline")),
                    )
                    .children(loaded.iter().map(|&slot| {
                        ActionButton::new(SharedString::from(format!(
                            "compare-reference-{}",
                            slot as usize
                        )))
                        .label(slot.label())
                        .palette(p)
                        .active(slot == reference)
                        .on_click(cx.listener(move |ws, _, _, cx| {
                            ws.candidate_panel.reference = Some(slot);
                            ws.compare_sort_delta = None;
                            cx.notify();
                        }))
                    }))
                    .child(
                        ActionButton::new("compare-disputed")
                            .label(I18n::t(locale, "candidate", "disputed"))
                            .active(filtered)
                            .palette(p)
                            .on_click(cx.listener(|ws, _, _, cx| {
                                ws.candidate_panel.changes_only = !ws.candidate_panel.changes_only;
                                cx.notify();
                            })),
                    )
                    .when(compatible, |el| {
                        el.child(div().text_meta().child(I18n::t(
                            locale,
                            "candidate",
                            if unanimous { "aligned" } else { "disagree" },
                        )))
                    }),
            )
        });
    let toolbar = toolbar.when(props.comparison_loading, |el| {
        el.child(
            div()
                .id("analysis-comparison-loading")
                .test_support()
                .text_meta()
                .text_color(p.muted)
                .child(I18n::t(locale, "workspace", "loading")),
        )
    });

    let toolbar = toolbar.when_some(props.comparison_error, |el, message| {
        let retry = props.callbacks.on_retry_comparison.clone();
        el.child(
            StatusBanner::new(
                "analysis-comparison-failed",
                BannerKind::Error,
                message.to_owned(),
            )
            .palette(p),
        )
        .child(
            ActionButton::new("analysis-comparison-retry")
                .label(I18n::t(locale, "workspace", "retry"))
                .on_click(move |ev, w, cx| retry(ev, w, cx)),
        )
    });
    if rows.is_empty() {
        return div()
            .id("analysis-compare-empty")
            .test_support()
            .v_flex()
            .gap(px(8.0))
            .child(toolbar)
            .when(
                !props.comparison_loading && props.comparison_error.is_none(),
                |el| {
                    el.child(
                        div()
                            .p(px(12.0))
                            .rounded(px(6.0))
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .text_meta()
                            .text_color(p.muted)
                            .child(I18n::t(
                                locale,
                                "candidate",
                                if filtered {
                                    "noDifferences"
                                } else {
                                    "noComparisonResults"
                                },
                            )),
                    )
                },
            )
            .into_any_element();
    }

    let played = I18n::t(locale, "app", "common.played");
    // Measure the visible notation and its badge in the fonts used below. Unusually
    // long moves can wrap while the numeric columns keep the same start in every row.
    let badge_width =
        table_text_width(window, played, FONT_SIZE_MICRO, FontWeight::NORMAL) + px(12.);
    let move_labels = rows
        .iter()
        .map(|row| candidate_notation(locale, pos, row.display_notation))
        .collect::<Vec<_>>();
    let move_width = rows
        .iter()
        .zip(&move_labels)
        .map(|(row, label)| {
            let weight = if row.played {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            };
            table_text_width(window, label, FONT_SIZE_TABLE, weight)
                + if row.played { badge_width } else { px(0.) }
        })
        .fold(px(48.), Pixels::max)
        .ceil()
        .min(px(216.));

    let rank_label = I18n::t(locale, "app", "analysis.rank");
    let equity_label = I18n::t(locale, "app", "common.equity");
    let loss_label = I18n::t(locale, "candidate", "loss");
    let depth_label = I18n::t(locale, "app", "analysis.depth");
    let has_comparison = loaded.len() > 1;
    // Reserve room for the widest rank and its arrow so equity stays aligned down a column.
    let rank_gap = px(12.);
    let rank_heading = table_text_width(window, rank_label, FONT_SIZE_MICRO, FontWeight::MEDIUM);
    let rank_widths = CompareEngineSlot::ALL.map(|slot| {
        let largest = props.compare_slots[slot as usize]
            .iter()
            .filter_map(|c| rank_of(slot, c))
            .max()
            .unwrap_or(1);
        let arrow = if slot == reference { "" } else { " ↓" };
        table_text_width(
            window,
            &format!("#{largest}{arrow}"),
            FONT_SIZE_TABLE,
            FontWeight::NORMAL,
        )
        .max(rank_heading)
        .ceil()
    });
    let best = props
        .compare_slots
        .map(|list| list.iter().find(|candidate| candidate.rank() == 1));
    let mixed_units = props.compare_slots.map(|list| {
        list.first()
            .is_some_and(|first| list.iter().any(|c| c.unit != first.unit))
    });

    let mut widths = Vec::with_capacity(1 + visible_slots.len());
    widths.push(layout.width(0, Fixed(move_width.into())));
    for (col_idx, &slot) in visible_slots.iter().enumerate() {
        let si = slot as usize;
        let default = if props.compare_slots[si].is_empty() {
            Fixed(124.)
        } else {
            Fill(184.)
        };
        widths.push(layout.width(col_idx + 1, default));
    }

    let compare_rows = layout.sorted(
        rows.iter().zip(move_labels),
        |(row, label), col| match col {
            0 => table::SortKey::text(label),
            c => visible_slots
                .get(c - 1)
                .and_then(|&slot| row.slots[slot as usize])
                .map_or(table::SortKey::Missing, |candidate| {
                    table::SortKey::equity(&candidate.unit, candidate.equity)
                }),
        },
    );
    let mut table = table::sized("analysis-compare-matrix", p, widths.iter().copied(), 6.).child(
        table::header("headings", p)
            .child(widths[0].apply(layout.heading_with(
                gpui_kit::base::TableHead::new("compare-move-header", 1),
                0,
                I18n::t(locale, "app", "common.move"),
                p,
                |_, _| {},
            )))
            .children(
                visible_slots
                    .iter()
                    .copied()
                    .enumerate()
                    .map(|(col_idx, slot)| {
                        let si = slot as usize;
                        let source = props.compare_slots[si].first().map(|c| {
                            if mixed_units[si] {
                                I18n::t(locale, "candidate", "mixedUnits")
                            } else {
                                c.unit_label(locale)
                            }
                        });
                        let on_sort = props.callbacks.on_toggle_compare_sort_delta.clone();
                        widths[col_idx + 1]
                            .apply(layout.heading(col_idx + 1, slot.label(), p))
                            .v_flex()
                            .child(div().h_flex().items_center().gap(px(4.)).when(
                                slot != reference,
                                |el| {
                                    el.child(
                                        ActionButton::new(SharedString::from(format!(
                                            "compare-sort-delta-{si}"
                                        )))
                                        .label(if delta_sort == Some(slot) {
                                            "|Δ| ↓"
                                        } else {
                                            "|Δ|"
                                        })
                                        .tooltip(I18n::format(
                                            locale,
                                            "candidate",
                                            "sortByDifference",
                                            &[
                                                ("engine", slot.label().into()),
                                                ("reference", reference.label().into()),
                                            ],
                                        ))
                                        .active(delta_sort == Some(slot))
                                        .disabled(!rows.iter().any(|row| row.delta(si).is_some()))
                                        .palette(p)
                                        .on_click(move |_, w, cx| on_sort(slot, w, cx)),
                                    )
                                },
                            ))
                            .child(
                                div()
                                    .h_flex()
                                    .text_micro()
                                    .gap(rank_gap)
                                    .child(
                                        div().w(rank_widths[si]).flex_shrink_0().child(rank_label),
                                    )
                                    .child(div().min_w_0().child(match source {
                                        Some(unit) => format!("{equity_label} ({unit})"),
                                        None => equity_label.to_owned(),
                                    })),
                            )
                    }),
            ),
    );

    for (ix, (row, label)) in compare_rows.into_iter().enumerate() {
        let on_prev = props.callbacks.on_compare_preview.clone();
        let default_preview = row
            .slots
            .iter()
            .zip(CompareEngineSlot::ALL)
            .find_map(|(candidate, slot)| candidate.map(|c| c.comparison_preview(slot)))
            .expect("each row has a candidate");
        let raw_path = default_preview.route.clone();
        let ref_rank =
            row.slots[reference as usize].and_then(|candidate| rank_of(reference, candidate));
        table = table.child(
            table::row(SharedString::from(format!("compare-row-{ix}")), ix + 2, p)
                .bg(if row.played { p.surface_alt } else { p.surface })
                .text_table()
                .tabular_nums()
                .cursor_pointer()
                .on_click(move |_, w, cx| on_prev(default_preview.clone(), w, cx))
                .child(
                    widths[0]
                        .apply(gpui_kit::base::TableCell::new(
                            SharedString::from(format!("compare-move-{ix}")),
                            1,
                        ))
                        .h_flex()
                        .items_center()
                        .gap(px(4.))
                        .tooltip(move |w, cx| Tooltip::new(raw_path.clone()).build(w, cx))
                        .min_w_0()
                        .flex_wrap()
                        .child(
                            div()
                                .font_weight(if row.played {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(p.text)
                                .child(label),
                        )
                        .when(row.played, |el| {
                            el.child(
                                div()
                                    .px(px(4.0))
                                    .rounded(px(3.0))
                                    .bg(p.selected)
                                    .text_micro()
                                    .text_color(p.accent)
                                    .child(played),
                            )
                        }),
                )
                .children(
                    visible_slots
                        .iter()
                        .copied()
                        .enumerate()
                        .map(|(col_idx, slot)| {
                            let si = slot as usize;
                            let column = widths[col_idx + 1]
                                .apply(table::cell(col_idx + 2))
                                .v_flex()
                                .self_stretch();
                            let cell_id = SharedString::from(format!("compare-cell-{ix}-{si}"));
                            let Some(candidate) = row.slots[si] else {
                                return column.child(
                                    div()
                                        .id(cell_id)
                                        .test_support()
                                        .v_flex()
                                        .w_full()
                                        .flex_1()
                                        .text_color(p.muted)
                                        .child("—")
                                        .on_click(|_, _, cx| cx.stop_propagation()),
                                );
                            };
                            let field = |name: &str, text: String| {
                                div()
                                    .id(SharedString::from(format!("compare-{name}-{ix}-{si}")))
                                    .test_support()
                                    .child(text)
                            };
                            let preview = candidate.comparison_preview(slot);
                            let selected = props.preview == Some(&preview);
                            let rank = preview.comparison.and_then(|(_, rank)| rank);
                            let arrow = match (slot != reference, ref_rank) {
                                (true, Some(xg)) if rank.is_some_and(|value| value < xg) => " ↑",
                                (true, Some(xg)) if rank.is_some_and(|value| value > xg) => " ↓",
                                _ => "",
                            };
                            let rank_text =
                                rank.map_or_else(|| "—".into(), |r| format!("#{r}{arrow}"));
                            let on_preview = props.callbacks.on_compare_preview.clone();
                            let delta_val = row.delta(si);
                            let delta_significant = delta_val
                                .and_then(|delta| match candidate.unit.as_str() {
                                    "cubeful" | "normalized_cubeful" => Some(delta.abs()),
                                    "mwc" => MatchEquityConversion::for_match_id(
                                        &pos.gnubg_match_id,
                                        pos.player,
                                    )
                                    .map(|conv| conv.delta_mwc_to_emg(delta.abs())),
                                    _ => None,
                                })
                                .is_some_and(|d| {
                                    d >= cx
                                        .try_global::<crate::app_context::AnalysisThresholds>()
                                        .copied()
                                        .unwrap_or_default()
                                        .0
                                        .error
                                });
                            let full_precision_tip = format!(
                                "{} · {} {} · {loss_label} {}{}",
                                preview.route,
                                equity_label,
                                candidate.equity_text(locale, 6),
                                candidate.difference_text(
                                    locale,
                                    candidate.loss(best[si]),
                                    6,
                                    false
                                ),
                                if slot != reference && has_comparison {
                                    format!(
                                        " · Δ {}",
                                        candidate.difference_text(locale, delta_val, 6, true)
                                    )
                                } else {
                                    String::new()
                                }
                            );
                            let metrics = div()
                                .h_flex()
                                .flex_wrap()
                                .items_center()
                                .gap_x(px(12.))
                                .gap_y(px(3.))
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .gap(rank_gap)
                                        .flex_shrink_0()
                                        .child(
                                            field("rank", rank_text)
                                                .w(rank_widths[si])
                                                .whitespace_nowrap()
                                                .text_color(p.muted),
                                        )
                                        .child(
                                            field("equity", candidate.equity_text(locale, digits))
                                                .font_weight(FontWeight::MEDIUM),
                                        ),
                                )
                                .child(
                                    field(
                                        "loss",
                                        format!(
                                            "{loss_label} {}",
                                            candidate.difference_text(
                                                locale,
                                                candidate.loss(best[si]),
                                                digits,
                                                false
                                            )
                                        ),
                                    )
                                    .text_micro()
                                    .whitespace_nowrap()
                                    .text_color(p.muted),
                                )
                                .child(
                                    field(
                                        "depth",
                                        candidate.depth.clone().unwrap_or_else(|| "—".into()),
                                    )
                                    .text_micro()
                                    .tooltip(move |w, cx| Tooltip::new(depth_label).build(w, cx)),
                                )
                                .when(slot != reference && has_comparison, |el| {
                                    el.child(
                                        field(
                                            "delta",
                                            format!(
                                                "Δ {}",
                                                candidate.difference_text(
                                                    locale, delta_val, digits, true
                                                )
                                            ),
                                        )
                                        .text_micro()
                                        .whitespace_nowrap()
                                        .when(delta_significant, |el| {
                                            el.px(px(4.0))
                                                .rounded(px(3.0))
                                                .bg(p.warning_bg)
                                                .text_color(p.warning_text)
                                                .font_weight(FontWeight::MEDIUM)
                                        })
                                        .when(!delta_significant, |el| el.text_color(p.muted)),
                                    )
                                });
                            column
                                .child(
                                    gpui_kit::base::Button::new(cell_id)
                                        .v_flex()
                                        .w_full()
                                        .flex_1()
                                        .items_stretch()
                                        .justify_start()
                                        .accessibility_label(preview.caption())
                                        .aria_selected(selected)
                                        .border_1()
                                        .border_color(if selected { p.accent } else { p.surface })
                                        .focus_visible(move |style| {
                                            style.border_2().border_color(p.accent)
                                        })
                                        .cursor_pointer()
                                        .tooltip(move |w, cx| {
                                            Tooltip::new(full_precision_tip.clone()).build(w, cx)
                                        })
                                        .on_click(move |_, w, cx| {
                                            cx.stop_propagation();
                                            on_preview(preview.clone(), w, cx)
                                        })
                                        .child(metrics)
                                        .when(selected, |el| {
                                            el.bg(p.selected).child(
                                                div()
                                                    .text_micro()
                                                    .text_color(p.accent)
                                                    .child(I18n::t(locale, "candidate", "preview")),
                                            )
                                        })
                                        .when(mixed_units[si], |el| {
                                            el.child(
                                                div()
                                                    .text_micro()
                                                    .child(candidate.unit_label(locale)),
                                            )
                                        }),
                                )
                                .when_some(candidate.rollout, |el, (id, slot)| {
                                    el.child(super::rollouts::imported_button(
                                        id,
                                        Some(slot),
                                        candidate_notation(locale, pos, &candidate.notation),
                                        locale,
                                    ))
                                })
                        }),
                ),
        );
    }

    div()
        .v_flex()
        .gap(px(8.0))
        .child(toolbar)
        .child(table::scroll("analysis-compare-scroll", table))
        .into_any_element()
}

// ── Dice Equity 6×6 Matrix ───────────────────────────────────────────────────

fn render_dice_subtab(
    props: &CheckerViewProps<'_>,
    cx: &mut gpui_kit::Context<AnalysisWorkspace>,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let p = props.palette;
    let on_retry = props.callbacks.on_dice_manual_retry.clone();
    let on_recalc = props.callbacks.on_dice_recalculate_dialog.clone();

    let Some(pos) = props.position else {
        return div()
            .text_meta()
            .text_color(p.muted)
            .child(I18n::t(locale, "app", "analysis.diceEmptyDescription"))
            .into_any_element();
    };

    let engine_name = match props.active_engine {
        MatchAnalysisEngine::Gnubg => "GNUbg",
        MatchAnalysisEngine::NeonGammonNative => "NeonGammon",
        MatchAnalysisEngine::Tachiai => "TachiAI",
        MatchAnalysisEngine::TachiaiEnhanced => "TachiAI Enhanced",
        MatchAnalysisEngine::Puretd => "PureTD",
    };

    let header = div()
        .h_flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(div().text_meta().text_color(p.muted).child(format!(
            "{} · {engine_name}",
            I18n::t(locale, "app", "analysis.diceEquity")
        )))
        .child(
            div().h_flex().gap(px(6.0)).child(
                ActionButton::new("dice-recalc-dialog-btn")
                    .label(I18n::t(locale, "app", "analysis.recalculateDice"))
                    .icon(ActionIconName::Dice)
                    .palette(p)
                    .on_click(move |ev, w, cx| on_recalc(ev, w, cx)),
            ),
        );

    let body = match props.dice_state {
        DiceTabState::Idle => div()
            .id("dice-state-idle")
            .test_support()
            .p(px(12.0))
            .rounded(px(6.0))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .text_meta()
            .text_color(p.muted)
            .child(I18n::t(locale, "app", "analysis.jobQueued"))
            .into_any_element(),

        DiceTabState::DeletedAwaitingExplicitRequest { .. } => {
            let retry_cb = on_retry.clone();
            div()
                .id("dice-state-deleted")
                .test_support()
                .v_flex()
                .gap(px(8.0))
                .p(px(12.0))
                .rounded(px(6.0))
                .bg(p.surface)
                .border_1()
                .border_color(p.border)
                .child(div().text_body().text_color(p.muted).child(I18n::t(
                    locale,
                    "app",
                    "analysis.diceDeleted",
                )))
                .child(
                    ActionButton::new("dice-calculate-after-delete-btn")
                        .label(I18n::t(locale, "app", "analysis.recalculateDice"))
                        .primary()
                        .palette(p)
                        .on_click(move |ev, w, cx| retry_cb(ev, w, cx)),
                )
                .into_any_element()
        }

        DiceTabState::Submitting { .. } => div()
            .id("dice-state-submitting")
            .test_support()
            .p(px(12.0))
            .rounded(px(6.0))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .text_meta()
            .text_color(p.muted)
            .child(I18n::t(locale, "app", "analysis.diceRunning"))
            .into_any_element(),

        DiceTabState::Running { progress, .. } => div()
            .id("dice-state-running")
            .test_support()
            .p(px(12.0))
            .rounded(px(6.0))
            .bg(p.selected)
            .border_1()
            .border_color(p.border)
            .text_meta()
            .tabular_nums()
            .text_color(p.text)
            .child(format!(
                "{} · {progress}%",
                I18n::t(locale, "app", "analysis.diceRunning")
            ))
            .into_any_element(),

        DiceTabState::Failed { error, .. } => {
            let retry_cb = on_retry.clone();
            let message = error.resolve(cx);
            StatusBanner::new("dice-state-failed", BannerKind::Error, message)
                .title(I18n::t(locale, "app", "analysis.failed"))
                .palette(p)
                .on_retry(
                    I18n::t(locale, "analysis-source", "retry"),
                    move |ev, w, cx| retry_cb(ev, w, cx),
                )
                .into_any_element()
        }

        DiceTabState::Ready {
            position_id,
            job_id,
            distribution,
            ..
        } => render_dice_matrix(
            pos,
            *position_id,
            *job_id,
            distribution,
            props.panel.dice_metric,
            props.selected_dice_cell,
            &props.callbacks,
            p,
            cx,
        )
        .into_any_element(),
    };

    div()
        .id("analysis-dice-equity-view")
        .test_support()
        .v_flex()
        .gap(px(8.0))
        .when(
            !matches!(props.dice_state, DiceTabState::Ready { .. }),
            |el| el.child(header),
        )
        .child(body)
        .into_any_element()
}

#[derive(Copy, Clone, Default, PartialEq, Eq)]
pub(super) enum DiceMetric {
    #[default]
    Equity,
    Delta,
    Percentile,
    Win,
    GammonLoss,
}

impl DiceMetric {
    fn value(self, r: &DiceRollEntry, dist: &DiceDistributionSnapshot) -> Option<f64> {
        let equity = r.best.equity;
        match self {
            Self::Equity => Some(equity),
            Self::Delta => Some(equity - dist.mean_equity),
            Self::Percentile => weighted_percentile(dist, equity),
            Self::Win | Self::GammonLoss => r
                .best
                .probabilities
                .get(if self == Self::Win { 0 } else { 4 })
                .copied()
                .filter(|v| (0.0..=1.0).contains(v)),
        }
        .filter(|v| v.is_finite())
    }
}

pub(super) fn weighted_percentile(dist: &DiceDistributionSnapshot, equity: f64) -> Option<f64> {
    if !equity.is_finite() || dist.rolls.len() != 21 {
        return None;
    }
    let mut seen = [[false; 6]; 6];
    let mut n = 0;
    for r in &dist.rolls {
        let [a, b] = r.dice;
        if !(1..=6).contains(&a) || !(1..=6).contains(&b) || !r.best.equity.is_finite() {
            return None;
        }
        if std::mem::replace(
            &mut seen[(a.max(b) - 1) as usize][(a.min(b) - 1) as usize],
            true,
        ) {
            return None;
        }
        if r.best.equity <= equity {
            n += if a == b { 1 } else { 2 };
        }
    }
    Some(f64::from(n) / 36.)
}

/// Floor for the symmetric half-span around `mean_equity` so near-flat
/// positions (e.g. closed boards or trivial bearoffs) stay softly tinted near
/// neutral instead of saturating tiny rounding noise.
const DICE_HEATMAP_MIN_HALF_SPAN: f64 = 0.05;

/// Mild power curve (`|Δ / span|^0.75`) that keeps moderate swings legible
/// even when one extreme double dominates the spread, while remaining strictly
/// monotonic and symmetric around `mean_equity`.
const DICE_HEATMAP_GAMMA: f64 = 0.75;

pub(super) fn dice_heatmap_half_span(dist: &DiceDistributionSnapshot) -> f64 {
    let max_abs_delta = dist
        .rolls
        .iter()
        .map(|r| (r.best.equity - dist.mean_equity).abs())
        .filter(|d| d.is_finite())
        .fold(0.0_f64, f64::max);
    max_abs_delta.max(DICE_HEATMAP_MIN_HALF_SPAN)
}

pub(super) fn dice_heatmap_intensity(equity: f64, mean_equity: f64, half_span: f64) -> f32 {
    if !equity.is_finite() || !mean_equity.is_finite() || !half_span.is_finite() || half_span <= 0.0
    {
        return 0.0;
    }
    let delta = equity - mean_equity;
    if delta == 0.0 {
        return 0.0;
    }
    let normalized = (delta.abs() / half_span).clamp(0.0, 1.0);
    let curved = normalized.powf(DICE_HEATMAP_GAMMA) as f32;
    if delta > 0.0 { curved } else { -curved }
}

pub(super) fn dice_equity_std_dev(dist: &DiceDistributionSnapshot) -> Option<f64> {
    if !dist.mean_equity.is_finite() {
        return None;
    }
    let mut weighted_sq = 0.0_f64;
    let mut total_weight = 0.0_f64;
    for r in &dist.rolls {
        if r.weight > 0 && r.best.equity.is_finite() {
            let w = f64::from(r.weight);
            let d = r.best.equity - dist.mean_equity;
            weighted_sq += w * d * d;
            total_weight += w;
        }
    }
    if total_weight <= 0.0 {
        return None;
    }
    Some((weighted_sq / total_weight).sqrt())
}

pub(super) fn dice_equity_extremes(
    dist: &DiceDistributionSnapshot,
) -> Option<(&DiceRollEntry, &DiceRollEntry)> {
    let canonical = |dice: [i32; 2]| (dice[0].max(dice[1]), dice[0].min(dice[1]));
    let mut worst: Option<&DiceRollEntry> = None;
    let mut best: Option<&DiceRollEntry> = None;
    for r in dist.rolls.iter().filter(|r| r.best.equity.is_finite()) {
        worst = Some(match worst {
            None => r,
            Some(cur) => {
                let cmp = r
                    .best
                    .equity
                    .total_cmp(&cur.best.equity)
                    .then_with(|| cur.weight.cmp(&r.weight))
                    .then_with(|| canonical(r.dice).cmp(&canonical(cur.dice)));
                if cmp.is_lt() { r } else { cur }
            }
        });
        best = Some(match best {
            None => r,
            Some(cur) => {
                let cmp = r
                    .best
                    .equity
                    .total_cmp(&cur.best.equity)
                    .then_with(|| r.weight.cmp(&cur.weight))
                    .then_with(|| canonical(cur.dice).cmp(&canonical(r.dice)));
                if cmp.is_gt() { r } else { cur }
            }
        });
    }
    let (w, b) = (worst?, best?);
    if (b.best.equity - w.best.equity).abs() <= 1e-6 {
        return None;
    }
    Some((w, b))
}

fn render_dice_heatmap_scale(half_span: f64, locale: Locale, p: NeonPalette) -> impl IntoElement {
    const HALF_SEGMENTS: usize = 10;

    let half_bar = |sign: f64| {
        let mut bar = div()
            .flex_1()
            .h(px(7.0))
            .h_flex()
            .rounded(px(3.5))
            .overflow_hidden()
            .border_1()
            .border_color(p.border);
        for i in 0..HALF_SEGMENTS {
            let frac = i as f64 / (HALF_SEGMENTS - 1) as f64;
            let u = if sign < 0.0 { -(1.0 - frac) } else { frac };
            let intensity = dice_heatmap_intensity(u * half_span, 0.0, half_span);
            let (bg, _) = p.equity_heatmap_colors(intensity);
            bar = bar.child(div().flex_1().h_full().bg(bg));
        }
        bar
    };

    div()
        .id("dice-equity-heatmap-scale")
        .test_support()
        .h_flex()
        .w_full()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .text_micro()
                .tabular_nums()
                .text_color(p.muted)
                .child(format_equity(locale, -half_span)),
        )
        .child(half_bar(-1.0))
        .child(
            div()
                .text_micro()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted)
                .child("Ø"),
        )
        .child(half_bar(1.0))
        .child(
            div()
                .text_micro()
                .tabular_nums()
                .text_color(p.muted)
                .child(format_equity(locale, half_span)),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_dice_matrix(
    position: &Position,
    position_id: Uuid,
    job_id: Option<Uuid>,
    dist: &DiceDistributionSnapshot,
    metric: DiceMetric,
    selected_cell: Option<[u8; 2]>,
    callbacks: &CheckerCallbacks,
    p: NeonPalette,
    cx: &mut gpui_kit::Context<AnalysisWorkspace>,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let actual_dice = <[i32; 2]>::try_from(position.dice.as_slice())
        .ok()
        .filter(|dice| dice.iter().all(|d| (1..=6).contains(d)));
    let selected = selected_cell
        .map(|dice| dice.map(i32::from))
        .or(actual_dice)
        .unwrap_or([1, 1]);
    let metrics = [
        (DiceMetric::Equity, I18n::t(locale, "app", "common.equity")),
        (DiceMetric::Delta, I18n::t(locale, "candidate", "meanDelta")),
        (
            DiceMetric::Percentile,
            I18n::t(locale, "candidate", "percentile"),
        ),
        (DiceMetric::Win, I18n::t(locale, "candidate", "winRate")),
        (
            DiceMetric::GammonLoss,
            I18n::t(locale, "candidate", "gammonRisk"),
        ),
    ];
    let available = |mode: DiceMetric| dist.rolls.iter().any(|r| mode.value(r, dist).is_some());
    let metric = if available(metric) {
        metric
    } else {
        DiceMetric::Equity
    };
    let selectors = div().h_flex().flex_wrap().gap(px(4.)).children(
        metrics
            .into_iter()
            .filter(|(mode, _)| available(*mode))
            .map(|(mode, label)| {
                ActionButton::new(SharedString::from(format!("dice-metric-{}", mode as u8)))
                    .label(label)
                    .tooltip(if mode == DiceMetric::Percentile {
                        I18n::t(locale, "candidate", "rollPercentile")
                    } else {
                        label
                    })
                    .active(metric == mode)
                    .palette(p)
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.candidate_panel.dice_metric = mode;
                        cx.notify();
                    }))
            }),
    );
    let half_span = dice_heatmap_half_span(dist);
    let volatility = dice_equity_std_dev(dist);
    let extremes = dice_equity_extremes(dist);
    let on_recalc = callbacks.on_dice_recalculate_dialog.clone();

    let summary_bar = div()
        .h_flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .text_meta()
        .text_color(p.muted)
        .child(format!(
            "{} · {}",
            dist.engine,
            format_ply(locale, dist.plies as u32)
        ))
        .child(I18n::t(locale, "app", "analysis.combinations"))
        .child(
            div()
                .h_flex()
                .items_center()
                .gap(px(8.0))
                .tabular_nums()
                .child(
                    div()
                        .text_table()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(format!("Ø {}", format_equity(locale, dist.mean_equity))),
                )
                .when_some(volatility, |el, sigma| {
                    let vol_tip = I18n::t(locale, "app", "analysis.volatilityTooltip").to_owned();
                    el.child(
                        div()
                            .id("dice-equity-volatility")
                            .test_support()
                            .text_meta()
                            .text_color(p.muted)
                            .tooltip(move |window, cx| {
                                Tooltip::new(vol_tip.clone()).build(window, cx)
                            })
                            .child(format!("σ {}", format_decimal(locale, sigma, 3, 3))),
                    )
                }),
        )
        .child(
            div()
                .h_flex()
                .gap(px(4.0))
                .child(
                    ActionButton::new("dice-recalc-dialog-btn")
                        .icon(ActionIconName::Refresh)
                        .dense_nav()
                        .tooltip(I18n::t(locale, "app", "analysis.recalculateDice"))
                        .palette(p)
                        .on_click(move |ev, w, cx| on_recalc(ev, w, cx)),
                )
                .when_some(job_id, |el, jid| {
                    let on_del = callbacks.on_dice_delete.clone();
                    el.child(
                        ActionButton::new("dice-delete-btn")
                            .icon(ActionIconName::Delete)
                            .dense_nav()
                            .danger()
                            .tooltip(I18n::t(locale, "app", "analysis.deleteDice"))
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                open_delete_dice_confirm(
                                    position_id,
                                    jid,
                                    on_del.clone(),
                                    window,
                                    cx,
                                )
                            }),
                    )
                }),
        );

    let rolled_label = I18n::t(locale, "app", "analysis.rolled");
    let grid = roll_grid(
        dist,
        metric,
        actual_dice,
        Some(selected),
        callbacks.on_dice_cell_click.clone(),
        locale,
        p,
    );

    let extremes_row = extremes.map(|(worst, best)| {
        let extreme_chip = |id: &'static str, label_key: &'static str, entry: &DiceRollEntry| {
            let [a, b] = entry.dice;
            let eq = format_equity(locale, entry.best.equity);
            let intensity = dice_heatmap_intensity(entry.best.equity, dist.mean_equity, half_span);
            let (bg, fg) = p.equity_heatmap_colors(intensity);
            let preview = Some(
                entry
                    .best
                    .path
                    .as_ref()
                    .unwrap_or(&entry.best.notation)
                    .clone(),
            );
            let on_select = callbacks.on_dice_cell_click.clone();
            let label = format!("{}: {a}–{b} ({eq})", I18n::t(locale, "app", label_key));
            gpui_kit::base::Button::new(id)
                .h_flex()
                .items_center()
                .gap(px(5.0))
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .bg(bg)
                .text_color(fg)
                .text_micro()
                .font_weight(FontWeight::SEMIBOLD)
                .tabular_nums()
                .cursor_pointer()
                .role(gpui_kit::accesskit::Role::Button)
                .aria_label(label.clone())
                .on_click(move |_, w, cx| on_select([a as u8, b as u8], preview.clone(), w, cx))
                .child(label)
        };
        div()
            .id("dice-equity-extremes")
            .test_support()
            .h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(extreme_chip(
                "dice-worst-roll-btn",
                "analysis.worstRoll",
                worst,
            ))
            .child(extreme_chip(
                "dice-best-roll-btn",
                "analysis.bestRoll",
                best,
            ))
    });

    let detail = dist.find_roll(selected[0], selected[1]).map(|entry| {
        let [a, b] = entry.dice;
        let probability = format_percent(locale, entry.probability, 2);
        let delta = entry.best.equity - dist.mean_equity;
        let (delta_bg, delta_fg) = p.equity_heatmap_colors(dice_heatmap_intensity(
            entry.best.equity,
            dist.mean_equity,
            half_span,
        ));
        div()
            .id("dice-selected-roll-caption")
            .test_support()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.0))
            .text_table()
            .tabular_nums()
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child(format!("{a}–{b}")),
            )
            .child(localize_decision(locale, &entry.best.notation))
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child(format_equity(locale, entry.best.equity)),
            )
            .child(
                div()
                    .id("dice-selected-roll-delta")
                    .test_support()
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded(px(3.0))
                    .bg(delta_bg)
                    .text_color(delta_fg)
                    .text_micro()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Δ {}", format_equity(locale, delta))),
            )
            .when(
                actual_dice.is_some_and(|dice| same_roll(dice, selected)),
                |el| el.child(div().text_micro().text_color(p.muted).child(rolled_label)),
            )
            .child(div().text_micro().text_color(p.muted).child(I18n::format(
                locale,
                "app",
                "analysis.probability",
                &[("value", probability.into())],
            )))
    });
    let mut legend = I18n::format(
        locale,
        "app",
        "analysis.distributionMethod",
        &[("plies", dist.plies.into())],
    );
    if actual_dice.is_some() {
        legend.push(' ');
        legend.push_str(I18n::t(locale, "app", "analysis.rolledLegend"));
    }
    div()
        .v_flex()
        .w_full()
        .max_w(px(660.0))
        .self_center()
        .gap(px(9.0))
        .child(summary_bar)
        .child(selectors)
        .child(grid)
        .when(
            matches!(metric, DiceMetric::Equity | DiceMetric::Delta),
            |el| el.child(render_dice_heatmap_scale(half_span, locale, p)),
        )
        .children(extremes_row)
        .children(detail)
        .child(div().text_meta().text_color(p.muted).child(legend))
}

/// A temporary line has no recorded roll or job, but the same equity scale.
pub(super) fn roll_grid(
    dist: &DiceDistributionSnapshot,
    metric: DiceMetric,
    actual_dice: Option<[i32; 2]>,
    selected: Option<[i32; 2]>,
    on_select: Action2Cb<[u8; 2], Option<String>>,
    locale: Locale,
    p: NeonPalette,
) -> impl IntoElement + use<> {
    let half_span = dice_heatmap_half_span(dist);
    let rolled_label = I18n::t(locale, "app", "analysis.rolled");
    let mut grid = div()
        .id("dice-equity-6x6-grid")
        .test_support()
        .v_flex()
        .w_full()
        .gap(px(3.0));

    for a in 1..=6 {
        let mut row = div().h_flex().gap(px(3.0));
        for b in 1..=6 {
            let roll = dist.find_roll(a, b);
            let actual = actual_dice.is_some_and(|dice| same_roll(dice, [a, b]));
            let selected = selected.is_some_and(|dice| same_roll(dice, [a, b]));
            let value = roll.and_then(|r| metric.value(r, dist));
            let (bg, fg) = value.map_or((p.surface_alt, p.muted), |v| {
                p.equity_heatmap_colors(match metric {
                    DiceMetric::Equity => dice_heatmap_intensity(v, dist.mean_equity, half_span),
                    DiceMetric::Delta => dice_heatmap_intensity(v, 0., half_span),
                    DiceMetric::GammonLoss => -(v as f32),
                    _ => (v * 2. - 1.) as f32,
                })
            });
            let equity = value
                .map(|v| {
                    if matches!(metric, DiceMetric::Equity | DiceMetric::Delta) {
                        format_equity(locale, v)
                    } else {
                        format_percent(locale, v, 1)
                    }
                })
                .unwrap_or_else(|| "—".into());
            let notation = roll
                .map(|r| localize_decision(locale, &r.best.notation))
                .unwrap_or_else(|| "—".into());
            let preview = roll.map(|r| r.best.path.as_ref().unwrap_or(&r.best.notation).clone());
            let mut title = I18n::format(
                locale,
                "app",
                "analysis.rollTitle",
                &[
                    ("first", a.into()),
                    ("second", b.into()),
                    ("move", notation.into()),
                ],
            );
            if let Some(r) = roll {
                let delta = r.best.equity - dist.mean_equity;
                title.push_str(&format!(" · Δ {}", format_equity(locale, delta)));
            }
            if actual {
                title.push_str(&format!(" · {rolled_label}"));
            }
            let on_select = on_select.clone();
            row = row.child(
                gpui_kit::base::Button::new(SharedString::from(format!("dice-cell-{a}-{b}")))
                    .flex_1()
                    .min_w_0()
                    .p(px(1.0))
                    .rounded(px(5.0))
                    .border_1()
                    .border_dashed()
                    .border_color(if actual {
                        p.text
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .cursor_pointer()
                    .role(gpui_kit::accesskit::Role::Button)
                    .aria_toggled(selected.into())
                    .aria_label(format!("{title} · {equity}"))
                    .tooltip(move |window, cx| Tooltip::new(title.clone()).build(window, cx))
                    .on_click(move |_, w, cx| on_select([a as u8, b as u8], preview.clone(), w, cx))
                    .child(
                        div()
                            .w_full()
                            .v_flex()
                            .items_center()
                            .py(px(3.0))
                            .gap(px(1.0))
                            .bg(bg)
                            .text_color(fg)
                            .rounded(px(3.0))
                            .border_2()
                            .border_color(if selected { p.accent } else { bg })
                            .child(div().text_micro().child(format!("{a} · {b}")))
                            .child(
                                div()
                                    .text_table()
                                    .font_weight(FontWeight::BOLD)
                                    .child(equity),
                            ),
                    ),
            );
        }
        grid = grid.child(row);
    }

    grid
}

fn open_delete_dice_confirm(
    position_id: Uuid,
    job_id: Uuid,
    on_confirm: Action2Cb<Uuid, Uuid>,
    window: &mut Window,
    cx: &mut App,
) {
    let cfg = ModalConfig::new(crate::i18n::UiText::localized("app", "analysis.deleteDice"))
        .size(ModalSize::Compact);
    open_modal_dialog(
        window,
        cx,
        cfg,
        move |_w: &mut Window, cx: &mut App| {
            let p = NeonTheme::current_palette(cx);
            div()
                .text_body()
                .text_color(p.text)
                .child(I18n::t(
                    current_locale(cx),
                    "app",
                    "analysis.confirmClearDice",
                ))
                .into_any_element()
        },
        Some(move |_w: &mut Window, cx: &mut App| {
            let p = NeonTheme::current_palette(cx);
            let cb = on_confirm.clone();
            div()
                .h_flex()
                .gap(px(8.0))
                .justify_end()
                .child(
                    ActionButton::new("confirm-del-dice-cancel")
                        .label(I18n::t(current_locale(cx), "profile", "cancel"))
                        .palette(p)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    ActionButton::new("confirm-del-dice-ok")
                        .label(I18n::t(current_locale(cx), "library", "delete"))
                        .danger_solid()
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            cb(position_id, job_id, window, cx);
                            window.close_dialog(cx);
                        }),
                )
                .into_any_element()
        }),
        None,
    );
}

// ── Observed Game / Match Rolls (21 unordered pairs) ─────────────────────────

fn render_observed_rolls_subtab(props: &CheckerViewProps<'_>, cx: &App) -> impl IntoElement {
    let locale = current_locale(cx);
    let p = props.palette;
    let on_scope = props.callbacks.on_select_observed_scope.clone();
    let on_retry = props.callbacks.on_retry_observed_rolls.clone();

    let scope_bar = div()
        .h_flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            RadioGroup::horizontal("observed-roll-scope")
                .flex_none()
                .selected_index(Some(usize::from(!props.observed_rolls_game_only)))
                .child(
                    Radio::new("observed-scope-game")
                        .label(I18n::t(locale, "app", "analysis.observedGame"))
                        .disabled(!props.has_current_game),
                )
                .child(I18n::t(locale, "app", "analysis.observed"))
                .on_change(move |&index, window, cx| on_scope(index == 0, window, cx)),
        )
        .when_some(props.observed_rolls, |el, stats| {
            el.child(
                div()
                    .text_meta()
                    .tabular_nums()
                    .text_color(p.muted)
                    .child(format!(
                        "{}: {}",
                        I18n::t(locale, "review-statistics", "total"),
                        stats.total
                    )),
            )
        });

    if let Some(err) = props.observed_rolls_error {
        return div()
            .v_flex()
            .gap(px(8.0))
            .child(scope_bar)
            .child(
                StatusBanner::new("observed-rolls-error", BannerKind::Error, err.to_string())
                    .palette(p)
                    .on_retry(
                        I18n::t(locale, "analysis-source", "retry"),
                        move |ev, w, cx| on_retry(ev, w, cx),
                    ),
            )
            .into_any_element();
    }

    let Some(stats) = props.observed_rolls else {
        return div()
            .v_flex()
            .gap(px(8.0))
            .child(scope_bar)
            .child(
                div()
                    .text_meta()
                    .text_color(p.muted)
                    .child(I18n::t(locale, "library", "loading")),
            )
            .into_any_element();
    };

    let max_observed = stats
        .rolls
        .iter()
        .map(|r| r.count as f64)
        .fold(0.0_f64, f64::max);
    let max_expected = stats
        .rolls
        .iter()
        .map(|r| (stats.total as f64) * r.expected_probability)
        .fold(0.0_f64, f64::max);
    let scale_max = max_observed.max(max_expected).max(1.0) as f32;

    let doubles_count: i64 = stats
        .rolls
        .iter()
        .filter(|r| r.dice[0] == r.dice[1])
        .map(|r| r.count)
        .sum();
    let doubles_pct = if stats.total > 0 {
        doubles_count as f64 / stats.total as f64
    } else {
        0.0
    };
    let total_pips: i64 = stats
        .rolls
        .iter()
        .map(|r| {
            let pips = if r.dice[0] == r.dice[1] {
                r.dice[0] * 4
            } else {
                r.dice[0] + r.dice[1]
            };
            i64::from(pips) * r.count
        })
        .sum();
    let avg_pips = if stats.total > 0 {
        total_pips as f64 / stats.total as f64
    } else {
        0.0
    };
    let has_player_split = stats.player_totals[0] > 0 || stats.player_totals[1] > 0;
    let summary_strip = div()
        .id("analysis-observed-rolls-summary")
        .test_support()
        .h_flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .px(px(8.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .text_micro()
        .tabular_nums()
        .child(div().text_color(p.text).child(I18n::format(
            locale,
            "candidate",
            "rollsDoublesSummary",
            &[
                ("count", Param::from(doubles_count)),
                ("pct", Param::from(format_percent(locale, doubles_pct, 1))),
            ],
        )))
        .child(div().text_color(p.muted).child(I18n::format(
            locale,
            "candidate",
            "rollsPipSummary",
            &[("avg", Param::from(format_decimal(locale, avg_pips, 2, 2)))],
        )))
        .when(has_player_split, |el| {
            el.child(div().text_color(p.muted).child(format!(
                "{}: {} · {}: {}",
                props.players[0], stats.player_totals[0], props.players[1], stats.player_totals[1]
            )))
        });

    let bars = div()
        .id("analysis-observed-rolls-bars")
        .test_support()
        .v_flex()
        .gap(px(3.0))
        .p(px(8.0))
        .rounded(px(6.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .children(stats.rolls.iter().map(|r| {
            let is_double = r.dice[0] == r.dice[1];
            let weight = if is_double { 1 } else { 2 };
            let expected_count = (stats.total as f64) * r.expected_probability;
            let bar_frac = (r.count as f32 / scale_max).clamp(0.0, 1.0);
            let exp_frac = (expected_count as f32 / scale_max).clamp(0.0, 1.0);
            let actual_pct = if stats.total > 0 {
                r.count as f64 / stats.total as f64
            } else {
                0.0
            };
            // Highlight noticeable over/under-representation when sample is meaningful
            let delta_ratio = if expected_count >= 1.0 {
                (r.count as f64 - expected_count) / expected_count.sqrt()
            } else {
                0.0
            };
            let bar_color = if delta_ratio >= 1.5 {
                p.success_text
            } else if delta_ratio <= -1.5 {
                p.warning_text
            } else if is_double {
                p.accent
            } else {
                p.control_border
            };

            div()
                .h_flex()
                .items_center()
                .gap(px(8.0))
                .text_table()
                .tabular_nums()
                .child(
                    div()
                        .w(px(32.0))
                        .flex_shrink_0()
                        .font_weight(if is_double {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(p.text)
                        .child(format!("{}–{}", r.dice[0], r.dice[1])),
                )
                .child(
                    div()
                        .w(px(28.0))
                        .flex_shrink_0()
                        .text_micro()
                        .text_color(p.muted)
                        .child(format!("{weight}/36")),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(90.0))
                        .h(px(12.0))
                        .relative()
                        .rounded(px(3.0))
                        .bg(p.surface_alt)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(bar_frac))
                                .rounded(px(3.0))
                                .bg(bar_color),
                        )
                        .when(expected_count > 0.0, |track| {
                            track.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left(relative(exp_frac))
                                    .w(px(1.5))
                                    .bg(p.text),
                            )
                        }),
                )
                .child(
                    div()
                        .w(px(26.0))
                        .flex_shrink_0()
                        .text_right()
                        .font_weight(if delta_ratio.abs() >= 1.5 {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if delta_ratio >= 1.5 {
                            p.success_text
                        } else if delta_ratio <= -1.5 {
                            p.warning_text
                        } else {
                            p.text
                        })
                        .child(format!("{}", r.count)),
                )
                .when(has_player_split, |row| {
                    row.child(
                        div()
                            .w(px(42.0))
                            .flex_shrink_0()
                            .text_right()
                            .text_micro()
                            .text_color(p.muted)
                            .child(format!("{}/{}", r.player_counts[0], r.player_counts[1])),
                    )
                })
                .child(
                    div()
                        .w(px(86.0))
                        .flex_shrink_0()
                        .text_right()
                        .text_micro()
                        .text_color(p.muted)
                        .child(format!(
                            "{} (exp {:.1})",
                            format_percent(locale, actual_pct, 1),
                            expected_count
                        )),
                )
        }));

    div()
        .v_flex()
        .gap(px(8.0))
        .child(scope_bar)
        .child(summary_strip)
        .child(bars)
        .into_any_element()
}
