//! Overview / Checker Inspector sub-views:
//! 1. `CandidateTable` (10 dense columns + Best/Played/Preview badges + depth,
//!    `MoveExplanationView`, collapsible **Opening Book** supporting both
//!    BackgammonDB checker+cube and XG `.ob` pre-roll evaluations).
//! 2. `PositionComparison` (**Compare moves**: 3-engine XG / GNUbg / NeonGammon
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
    DiceRollEntry, DiceTabState, same_roll,
};
use super::{AnalysisWorkspace, comparison_picker::comparison_picker};
use crate::i18n::current_locale;
use crate::review::move_explanation::{MoveExplanationView, explain_checker_plays};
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
    px,
};
use neondojo::{
    analysis_catalog::{AnalysisCatalogEntry, SelectedPositionAnalysis},
    api::MatchAnalysisEngine,
    model::{DiceStats, Position},
    opening_book::{BookLookup, BookLookupStatus},
};
use neondojo_i18n::{
    I18n, Locale, Param, format_decimal, format_equity, format_percent, format_ply,
    localize_decision,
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
    pub on_retry_comparison: ClickCb,
    pub on_dice_cell_click: Action2Cb<[u8; 2], Option<String>>,
    pub on_dice_manual_retry: ClickCb,
    pub on_dice_recalculate_dialog: ClickCb,
    pub on_dice_delete: Action2Cb<Uuid, Uuid>,
    pub on_select_observed_scope: ActionCb<bool>,
    pub on_retry_observed_rolls: ClickCb,
}

/// Snapshot of Overview / Checker sub-view state.
pub struct CheckerViewProps<'a> {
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
    pub compare_slots: [&'a [CheckerCandidate]; 3],
    pub compare_slot_ids: [&'a Option<String>; 3],
    pub catalog_items: &'a [AnalysisCatalogEntry],
    pub catalog_selected: Option<&'a AnalysisCatalogEntry>,
    pub compare_sort_delta: Option<CompareEngineSlot>,
    pub comparison_loading: bool,
    pub comparison_error: Option<&'a str>,
    pub dice_state: &'a DiceTabState,
    pub selected_dice_cell: Option<[u8; 2]>,
    pub observed_rolls: Option<&'a DiceStats>,
    pub observed_rolls_game_only: bool,
    pub has_current_game: bool,
    pub observed_rolls_error: Option<&'a str>,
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
    super::rollouts::checker_button(
        pos,
        choices,
        props.callbacks.on_preview_candidate.clone(),
        locale,
    )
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
    cx: &App,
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

    let candidates = props
        .position_result
        .map(|result| extract_candidates(result, pos.player, None))
        .unwrap_or_default();
    let best = candidates.iter().find(|c| c.rank() == 1);
    let mixed_units = candidates
        .first()
        .is_some_and(|first| candidates.iter().any(|c| c.unit != first.unit));
    let played_key = board_key(pos, &pos.notation);

    let header = div()
        .h_flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .text_meta()
                .text_color(p.muted)
                .child(match props.position_result {
                    Some(res) => format!(
                        "{}{}{}",
                        res.engine,
                        res.depth
                            .as_deref()
                            .map(|d| format!(" · {d}"))
                            .unwrap_or_default(),
                        candidates
                            .first()
                            .map(|c| format!(
                                " · {}",
                                if mixed_units {
                                    I18n::t(locale, "candidate", "mixedUnits")
                                } else {
                                    c.unit_label(locale)
                                }
                            ))
                            .unwrap_or_default()
                    ),
                    None if props.position_result_loading => {
                        I18n::t(locale, "analysis-catalog", "loading").to_string()
                    }
                    None => I18n::t(locale, "analysis-catalog", "missing").to_string(),
                }),
        )
        .when(!candidates.is_empty(), |el| {
            el.child(checker_rollout_button(props, pos, &candidates, locale))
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
        );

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
        let move_gap = px(4.);
        let mut move_width = px(100.);
        let mut candidate_rows = Vec::with_capacity(candidates.len());
        for cand in &candidates {
            let notation = candidate_notation(locale, pos, &cand.notation);
            let depth = cand.depth.as_deref().unwrap_or("—");
            let is_played = board_key(pos, cand.preview()) == played_key;
            let weight = if cand.rank() == 1 || is_played {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            };
            let notation_width = table_text_width(window, &notation, FONT_SIZE_TABLE, weight);
            let depth_width = table_text_width(window, depth, FONT_SIZE_MICRO, FontWeight::NORMAL);
            move_width = move_width.max(notation_width.ceil() + move_gap + depth_width.ceil());
            candidate_rows.push((cand, notation, depth, is_played, weight));
        }

        let layout = table::Layout::new("analysis-candidate-table", cx);
        let widths = layout.widths([
            Fixed(22.),
            Fixed(move_width.into()),
            Fixed(72.),
            Fixed(56.),
            Fixed(52.),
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
        let mut container = table::sized("analysis-candidate-table", p, widths, 4.).child(
            table::header("headings", p).gap(px(4.)).children(
                headings.into_iter().enumerate().map(|(i, label)| {
                    widths[i].apply(if i >= 3 {
                        layout.heading_end(i, label, p)
                    } else {
                        layout.heading(i, label, p)
                    })
                }),
            ),
        );

        let candidate_rows =
            layout.sorted(candidate_rows, |(cand, notation, _, played, _), col| {
                use table::SortKey as Key;
                match col {
                    0 => Key::number(cand.rank()),
                    1 => Key::text(notation),
                    2 => Key::number(i32::from(cand.rank() == 1) * 2 + i32::from(*played)),
                    3 => Key::equity(&cand.unit, cand.equity),
                    4 => Key::optional(cand.loss(best)),
                    5..=10 => Key::optional(cand.outcomes()[col - 5]),
                    _ => Key::Missing,
                }
            });
        for (ix, (cand, notation, depth, is_played, weight)) in
            candidate_rows.into_iter().enumerate()
        {
            let loss = cand.loss(best);
            let is_best = cand.rank() == 1;
            let is_preview = props
                .preview
                .is_some_and(|p| p.route.eq_ignore_ascii_case(cand.preview()));
            let notation_click = cand.preview().to_owned();
            let raw_path = notation_click.clone();
            let on_preview = props.callbacks.on_preview_candidate.clone();
            let rollout_button = cand.rollout.map(|(id, slot)| {
                super::rollouts::imported_button(id, Some(slot), notation.clone(), locale)
            });

            let outcomes = cand.outcomes();
            let prob_cell = |idx: usize| -> String {
                outcomes[idx]
                    .map(|v| format_percent(locale, v, 1))
                    .unwrap_or_else(|| "—".to_string())
            };

            container = container.child(
                table::row(
                    SharedString::from(format!("candidate-row-{}-{}", cand.rank(), cand.preview())),
                    ix + 2,
                    p,
                )
                .gap(px(4.))
                .bg(if is_preview {
                    p.selected_row_bg()
                } else if is_played {
                    p.surface_alt.into()
                } else {
                    p.surface.into()
                })
                .cursor_pointer()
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
                                        .id(SharedString::from(format!("candidate-move-{ix}")))
                                        .test_support()
                                        .tooltip(move |w, cx| {
                                            Tooltip::new(raw_path.clone()).build(w, cx)
                                        })
                                        .child(notation),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("candidate-depth-{ix}")))
                                        .test_support()
                                        .text_micro()
                                        .text_color(p.muted)
                                        .child(depth.to_owned()),
                                ),
                        )
                        .when_some(rollout_button, |el, button| el.child(button)),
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
                        .child(cand.equity_text(locale, 3))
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
                        .text_right()
                        .text_color(p.text)
                        .child(cand.difference_text(locale, loss, 3, false)),
                )
                .children((0..outcomes.len()).map(|idx| {
                    widths[5 + idx]
                        .apply(table::cell(6 + idx))
                        .text_right()
                        .text_color(if idx % 3 == 0 { p.text } else { p.muted })
                        .child(prob_cell(idx))
                })),
            );
        }
        table::scroll("candidate-scroll", container).into_any_element()
    };

    // Synchronous MoveExplanationView comparing best vs played/previewed play
    let explanation_view = best.and_then(|best| {
        let compare_notation = props
            .preview
            .map_or(pos.notation.as_str(), |p| p.route.as_str());
        if compare_notation
            .trim()
            .eq_ignore_ascii_case(best.preview().trim())
        {
            return None;
        }
        let board_arr: [i32; 26] = pos.board.as_slice().try_into().ok()?;
        let dice_arr: [i32; 2] = pos.dice.as_slice().try_into().ok()?;
        let expl = explain_checker_plays(
            board_arr,
            pos.player,
            dice_arr,
            best.preview(),
            compare_notation,
        )
        .ok()?;
        let best_chances = best.explanation_chances();
        let played_chances: Option<[f64; 6]> = candidates
            .iter()
            .find(|c| {
                c.preview()
                    .trim()
                    .eq_ignore_ascii_case(compare_notation.trim())
            })
            .and_then(CheckerCandidate::explanation_chances);
        Some(
            MoveExplanationView::from_explanation(
                "analysis-move-explanation",
                best.notation.clone(),
                compare_notation.to_string(),
                &expl,
                best_chances,
                played_chances,
            )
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

// ── 3-Engine Compare Moves Matrix ────────────────────────────────────────────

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
    let rows = build_candidate_compare_rows(pos, props.compare_slots, delta_sort);
    let toolbar = div().h_flex().flex_wrap().gap(px(6.0)).children(
        CompareEngineSlot::ALL
            .into_iter()
            .enumerate()
            .map(|(si, slot)| {
                let matching =
                    comparison_options(props.catalog_items, props.catalog_selected, pos, slot);
                let selected = props.compare_slot_ids[si]
                    .as_deref()
                    .and_then(|id| matching.iter().find(|e| e.id == id))
                    .or_else(|| matching.first());
                comparison_picker(
                    [
                        "compare-slot-pick-0",
                        "compare-slot-pick-1",
                        "compare-slot-pick-2",
                    ][si],
                    slot.label(),
                    &matching,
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
            }),
    );

    let defaults = props
        .position_result
        .map(|r| extract_candidates(r, pos.player, None))
        .unwrap_or_default();
    let toolbar = toolbar.child(checker_rollout_button(props, pos, &defaults, locale));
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
                            .child(I18n::t(locale, "candidate", "noComparisonResults")),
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
    let has_xg_comparison = !props.compare_slots[0].is_empty()
        && props.compare_slots[1..].iter().any(|list| !list.is_empty());
    let best = props
        .compare_slots
        .map(|list| list.iter().find(|candidate| candidate.rank() == 1));
    let mixed_units = props.compare_slots.map(|list| {
        list.first()
            .is_some_and(|first| list.iter().any(|c| c.unit != first.unit))
    });
    let engines = props.compare_slots.map(|slot| {
        if slot.is_empty() {
            Fixed(130.)
        } else {
            Fill(130.)
        }
    });
    let widths = layout.widths([Fixed(move_width.into()), engines[0], engines[1], engines[2]]);
    let compare_rows = layout.sorted(
        rows.iter().zip(move_labels),
        |(row, label), col| match col {
            0 => table::SortKey::text(label),
            1..=3 => row.slots[col - 1].map_or(table::SortKey::Missing, |candidate| {
                table::SortKey::equity(&candidate.unit, candidate.equity)
            }),
            _ => table::SortKey::Missing,
        },
    );
    let mut table =
        table::sized("analysis-compare-matrix", p, widths, 6.).child(
            table::header("headings", p)
                .child(widths[0].apply(layout.heading_with(
                    gpui_kit::base::TableHead::new("compare-move-header", 1),
                    0,
                    I18n::t(locale, "app", "common.move"),
                    p,
                    |_, _| {},
                )))
                .children(
                    CompareEngineSlot::ALL
                        .into_iter()
                        .enumerate()
                        .map(|(si, slot)| {
                            let source = props.compare_slots[si].first().map(|c| {
                                if mixed_units[si] {
                                    I18n::t(locale, "candidate", "mixedUnits")
                                } else {
                                    c.unit_label(locale)
                                }
                            });
                            let on_sort = props.callbacks.on_toggle_compare_sort_delta.clone();
                            widths[si + 1]
                                .apply(layout.heading(si + 1, slot.label(), p))
                                .v_flex()
                                .child(div().h_flex().items_center().gap(px(4.)).when(
                                    si != 0,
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
                                                "sortByXgDifference",
                                                &[("engine", slot.label().into())],
                                            ))
                                            .active(delta_sort == Some(slot))
                                            .disabled(
                                                !rows.iter().any(|row| row.delta(si).is_some()),
                                            )
                                            .palette(p)
                                            .on_click(move |_, w, cx| on_sort(slot, w, cx)),
                                        )
                                    },
                                ))
                                .child(div().text_micro().child(match source {
                                    Some(unit) => format!("{rank_label} · {equity_label} ({unit})"),
                                    None => format!("{rank_label} · {equity_label}"),
                                }))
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
        let ref_rank = row.slots[0].and_then(|candidate| candidate.xg_equity_rank);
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
                .children(row.slots.iter().enumerate().map(|(si, slot)| {
                    let column = widths[si + 1]
                        .apply(table::cell(si + 2))
                        .v_flex()
                        .self_stretch();
                    let cell_id = SharedString::from(format!("compare-cell-{ix}-{si}"));
                    let Some(candidate) = slot else {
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
                    let preview = candidate.comparison_preview(CompareEngineSlot::ALL[si]);
                    let selected = props.preview == Some(&preview);
                    let rank = preview.comparison.and_then(|(_, rank)| rank);
                    let arrow = match (si, ref_rank) {
                        (1 | 2, Some(xg)) if candidate.rank < xg => " ↑",
                        (1 | 2, Some(xg)) if candidate.rank > xg => " ↓",
                        _ => "",
                    };
                    let rank_text = rank.map_or_else(|| "—".into(), |r| format!("#{r}{arrow}"));
                    let on_preview = props.callbacks.on_compare_preview.clone();
                    let raw_path = preview.route.clone();
                    let metrics = div()
                        .h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(8.))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap(px(5.))
                                .flex_shrink_0()
                                .child(field("rank", rank_text).text_color(p.muted))
                                .child(
                                    field("equity", candidate.equity_text(locale, 6))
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
                                        6,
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
                        .when(si != 0 && has_xg_comparison, |el| {
                            el.child(
                                field(
                                    "delta",
                                    format!(
                                        "Δ {}",
                                        candidate.difference_text(locale, row.delta(si), 6, true)
                                    ),
                                )
                                .text_micro()
                                .whitespace_nowrap()
                                .text_color(p.muted),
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
                                .focus_visible(move |style| style.border_2().border_color(p.accent))
                                .cursor_pointer()
                                .tooltip(move |w, cx| Tooltip::new(raw_path.clone()).build(w, cx))
                                .on_click(move |_, w, cx| {
                                    cx.stop_propagation();
                                    on_preview(preview.clone(), w, cx)
                                })
                                .child(metrics)
                                .when(selected, |el| {
                                    el.bg(p.selected).child(
                                        div().text_micro().text_color(p.accent).child(I18n::t(
                                            locale,
                                            "candidate",
                                            "preview",
                                        )),
                                    )
                                })
                                .when(mixed_units[si], |el| {
                                    el.child(div().text_micro().child(candidate.unit_label(locale)))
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
                })),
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

fn render_dice_subtab(props: &CheckerViewProps<'_>, cx: &App) -> impl IntoElement {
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
    selected_cell: Option<[u8; 2]>,
    callbacks: &CheckerCallbacks,
    p: NeonPalette,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let actual_dice = <[i32; 2]>::try_from(position.dice.as_slice())
        .ok()
        .filter(|dice| dice.iter().all(|d| (1..=6).contains(d)));
    let selected = selected_cell
        .map(|dice| dice.map(i32::from))
        .or(actual_dice)
        .unwrap_or([1, 1]);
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
            let selected = same_roll(selected, [a, b]);
            let (bg, fg) = match roll {
                Some(r) => {
                    let intensity =
                        dice_heatmap_intensity(r.best.equity, dist.mean_equity, half_span);
                    p.equity_heatmap_colors(intensity)
                }
                None => (p.surface_alt, p.muted),
            };
            let equity = roll
                .map(|r| format_equity(locale, r.best.equity))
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
            let on_select = callbacks.on_dice_cell_click.clone();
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
        .child(grid)
        .child(render_dice_heatmap_scale(half_span, locale, p))
        .children(extremes_row)
        .children(detail)
        .child(div().text_meta().text_color(p.muted).child(legend))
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

    let max_count = stats
        .rolls
        .iter()
        .map(|r| r.count)
        .max()
        .unwrap_or(1)
        .max(1) as f32;

    let bars =
        div()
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
                let bar_frac = (r.count as f32 / max_count).clamp(0.0, 1.0);
                let bar_width = (bar_frac * 180.0).max(if r.count > 0 { 4.0 } else { 0.0 });
                let actual_pct = if stats.total > 0 {
                    r.count as f64 / stats.total as f64
                } else {
                    0.0
                };

                div()
                    .h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_table()
                    .tabular_nums()
                    .child(
                        div()
                            .w(px(34.0))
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
                            .text_micro()
                            .text_color(p.muted)
                            .child(format!("{weight}/36")),
                    )
                    .child(
                        div()
                            .w(px(180.0))
                            .h(px(10.0))
                            .rounded(px(3.0))
                            .bg(p.surface_alt)
                            .overflow_hidden()
                            .child(div().h_full().w(px(bar_width)).rounded(px(3.0)).bg(
                                if is_double {
                                    p.accent
                                } else {
                                    p.control_border
                                },
                            )),
                    )
                    .child(
                        div()
                            .w(px(28.0))
                            .text_right()
                            .text_color(p.text)
                            .child(format!("{}", r.count)),
                    )
                    .child(
                        div()
                            .flex_1()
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
        .child(bars)
        .into_any_element()
}
