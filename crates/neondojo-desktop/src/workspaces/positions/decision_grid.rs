//! Dedicated `DataTable` host and delegate for `DecisionSearchView`.
//!
//! Mirrors `library::match_grid::MatchTableHost`: `TableState` is updated ONLY
//! on explicit state transitions (`sync_table`) — never inside `render()`.

use super::columns::{DecisionTableColumn, POSITION_SELECTION_LIMIT};
use super::decision_search::{DecisionHitRow, DecisionSearchView, decision_kind_label};
use super::{checker_theme_label, game_plan_label, mistake_kind_label};
use crate::i18n::{LocaleGlobal, current_locale};
use crate::review::severity::SeverityStyle;
use crate::theme::{NeonTheme, NeonTypographyExt};
use crate::ui::icons::{ActionIconName, action_icon};
use crate::ui::table_checkbox;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Subscription, TestSupportExt,
    WeakEntity, Window,
    base::StyledExt,
    component::{
        Disableable, Sizable,
        table::{Column, ColumnSort, DataTable, TableDelegate, TableEvent, TableState},
    },
    div, px,
};
use neondojo::recurring_mistakes::LossDirection;
use neondojo_i18n::{I18n, Locale, format_decimal, format_int, localize_decision};

#[derive(Clone, Copy, PartialEq, Eq)]
enum DecisionGridColumn {
    Select,
    Data(DecisionTableColumn),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DecisionColumnSpec {
    kind: DecisionGridColumn,
    width: u32,
    sort: Option<ColumnSort>,
}

pub(super) struct DecisionGrid {
    owner: WeakEntity<DecisionSearchView>,
    columns: Vec<DecisionColumnSpec>,
    locale: Locale,
}

impl DecisionGrid {
    pub(super) fn new(owner: WeakEntity<DecisionSearchView>, locale: Locale) -> Self {
        Self {
            owner,
            columns: Vec::new(),
            locale,
        }
    }
}

pub(super) struct DecisionSearchTableHost {
    table: Entity<TableState<DecisionGrid>>,
    _subscriptions: Vec<Subscription>,
}

impl DecisionSearchTableHost {
    pub(super) fn new(table: Entity<TableState<DecisionGrid>>, cx: &mut Context<Self>) -> Self {
        let sub_table = cx.observe(&table, |_, _, cx| cx.notify());
        let sub_locale = cx.observe_global::<LocaleGlobal>(|_, cx| cx.notify());
        let sub_theme = cx.observe_global::<NeonTheme>(|_, cx| cx.notify());
        Self {
            table,
            _subscriptions: vec![sub_table, sub_locale, sub_theme],
        }
    }
}

impl Render for DecisionSearchTableHost {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);

        div()
            .id("decision-search-table-scroll")
            .test_support()
            .v_flex()
            .w_full()
            .flex_1()
            .min_h(px(180.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .overflow_hidden()
            .child(
                DataTable::new(&self.table)
                    .with_size(px(34.0))
                    .header_row_height(px(32.0))
                    .accessibility_label(I18n::t(locale, "decision-search", "title"))
                    .bordered(false)
                    .stripe(false),
            )
    }
}

impl DecisionSearchView {
    pub(super) fn sync_table(&self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let mut columns = Vec::with_capacity(self.table_layout.visible_columns.len() + 1);
        columns.push(DecisionColumnSpec {
            kind: DecisionGridColumn::Select,
            width: 34,
            sort: None,
        });
        for &kind in &self.table_layout.visible_columns {
            columns.push(DecisionColumnSpec {
                kind: DecisionGridColumn::Data(kind),
                width: self.table_layout.width_for(kind),
                sort: (!self.blind).then_some(if kind != self.sort_column {
                    ColumnSort::Default
                } else {
                    match self.direction {
                        LossDirection::Asc => ColumnSort::Ascending,
                        LossDirection::Desc => ColumnSort::Descending,
                    }
                }),
            });
        }
        self.table_state.update(cx, |table, cx| {
            let delegate = table.delegate_mut();
            delegate.columns = columns;
            delegate.locale = locale;
            table.refresh(cx);
        });
        self.table_host.update(cx, |_, cx| cx.notify());
    }

    pub(super) fn on_table_event(
        &mut self,
        table: Entity<TableState<DecisionGrid>>,
        event: &TableEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            TableEvent::ColumnWidthsChanged(widths) => {
                let mut changed = false;
                for (spec, width) in table.read(cx).delegate().columns.iter().zip(widths) {
                    if let DecisionGridColumn::Data(col) = spec.kind {
                        let width = f32::from(*width).round() as u32;
                        if width != spec.width {
                            self.table_layout.set_width(col, width);
                            changed = true;
                        }
                    }
                }
                if changed {
                    self.persist_table_preferences(cx);
                    cx.notify();
                }
            }
            TableEvent::SelectRow(row_ix) => {
                if let Some(hit) = self.items().get(*row_ix) {
                    let key = hit.ref_key();
                    self.select_row_key_only(key, cx);
                }
            }
            _ => {}
        }
    }
}

/// Compact source display (e.g. `GNUbg 3p`, `NG 3p`, `XG 4p`, `BGB 3p`).
pub(super) fn format_compact_source(hit: &DecisionHitRow) -> (String, String) {
    let lower = hit.engine.to_lowercase();
    let short_engine = if lower.contains("neongammon") {
        "NG"
    } else if lower.contains("gnubg") || lower.contains("gnu") {
        "GNUbg"
    } else if lower.contains("tachiai enhanced") || lower.contains("tachiai_enhanced") {
        "TachiAI+"
    } else if lower.contains("bgblitz") || lower.contains("tachiai") {
        "BGB"
    } else if lower.contains("xg") || lower.contains("extreme") {
        "XG"
    } else if lower.contains("puretd") {
        "PureTD"
    } else {
        hit.engine.as_str()
    };
    let compact = if let Some(plies) = hit.plies {
        format!("{short_engine} {plies}p")
    } else if let Some(d) = hit.depth.as_deref().filter(|d| !d.is_empty()) {
        format!("{short_engine} {d}")
    } else {
        short_engine.to_owned()
    };
    (compact, source_with_depth(hit, &hit.engine))
}

/// The engine under the given name, with the depth it reached.
pub(super) fn source_with_depth(hit: &DecisionHitRow, engine: &str) -> String {
    match (hit.depth.as_deref(), hit.plies) {
        (Some(depth), _) if !depth.is_empty() => format!("{engine} · {depth}"),
        (_, Some(plies)) => format!("{engine} · {plies}-ply"),
        _ => engine.to_owned(),
    }
}

/// Compact score display (`8a/6a`, `8a/6a C`, or Money).
pub(super) fn format_compact_score(locale: Locale, hit: &DecisionHitRow) -> String {
    if hit.match_length == 0 {
        return I18n::t(locale, "position-editor", "moneyShort").to_owned();
    }
    match hit.away {
        Some([own, opp]) => {
            if hit.crawford {
                format!("{own}a/{opp}a C")
            } else {
                format!("{own}a/{opp}a")
            }
        }
        None => "—".into(),
    }
}

/// Compact cube display (`1`, `2 (W)`, `2 (B)`).
pub(super) fn format_compact_cube(locale: Locale, hit: &DecisionHitRow) -> String {
    let val = format_int(locale, i64::from(hit.cube_value));
    match hit.cube_owner {
        Some(0) => format!("{val} (W)"),
        Some(1) => format!("{val} (B)"),
        _ => val,
    }
}

impl TableDelegate for DecisionGrid {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, cx: &App) -> usize {
        self.owner
            .upgrade()
            .map_or(0, |owner| owner.read(cx).items().len())
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let spec = self.columns[col_ix];
        match spec.kind {
            DecisionGridColumn::Select => Column::new("select", "")
                .p_0()
                .width(px(spec.width as f32))
                .min_width(px(32.0))
                .max_width(px(40.0))
                .resizable(false),
            DecisionGridColumn::Data(col_kind) => {
                let mut col = Column::new(
                    col_kind.id(),
                    I18n::t(self.locale, "decision-search", col_kind.id()),
                )
                .p_0()
                .width(px(spec.width as f32))
                .min_width(px(col_kind.spec().min_width as f32))
                .max_width(px(520.0))
                .resizable(true);
                col.sort = spec.sort;
                col
            }
        }
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let spec = self.columns[col_ix];
        let locale = self.locale;
        let p = NeonTheme::current_palette(cx);

        let col_kind = match spec.kind {
            DecisionGridColumn::Select => {
                let Some(owner) = self.owner.upgrade() else {
                    return div().into_any_element();
                };
                let ws = owner.read(cx);
                let page_keys: Vec<String> =
                    ws.items().iter().map(DecisionHitRow::ref_key).collect();
                let selected_on_page = page_keys
                    .iter()
                    .filter(|k| ws.selected_keys().contains(k))
                    .count();
                let all_selected = !page_keys.is_empty() && selected_on_page == page_keys.len();
                let at_limit = ws.selected_keys().len() >= POSITION_SELECTION_LIMIT;
                return div()
                    .size_full()
                    .h_flex()
                    .items_center()
                    .justify_center()
                    .child(
                        table_checkbox("ds-select-page-checkbox")
                            .accessibility_label(I18n::t(locale, "decision-search", "selectPage"))
                            .checked(all_selected)
                            .indeterminate(selected_on_page > 0 && !all_selected)
                            .disabled(page_keys.is_empty() || (at_limit && !all_selected))
                            .on_change(move |&checked, _, cx| {
                                owner.update(cx, |v, cx| {
                                    v.toggle_selection(&page_keys, checked, cx);
                                });
                            }),
                    )
                    .into_any_element();
            }
            DecisionGridColumn::Data(k) => k,
        };

        let label = match col_kind {
            DecisionTableColumn::Move => I18n::t(locale, "decision-search", "moveShort"),
            other => I18n::t(locale, "decision-search", other.id()),
        };
        let full_label = I18n::t(locale, "decision-search", col_kind.id());

        if spec.sort.is_none() {
            return div()
                .px(px(6.))
                .text_table_heading()
                .text_color(p.muted)
                .child(label)
                .into_any_element();
        }
        let owner = self.owner.clone();
        let icon = match spec.sort {
            Some(ColumnSort::Ascending) => Some(ActionIconName::SortUp),
            Some(ColumnSort::Descending) => Some(ActionIconName::SortDown),
            _ => None,
        };
        let mut btn =
            gpui_kit::base::Button::new(SharedString::from(format!("ds-sort-{}", col_kind.id())))
                .accessibility_label(full_label)
                .tab_index(0)
                .focus_visible(move |s| s.border_2().border_color(p.accent).rounded(px(4.0)))
                .flex_1()
                .min_w_0()
                .h_full()
                .h_flex()
                .items_center()
                .gap(px(4.0))
                .px(px(6.0))
                .text_table_heading()
                .text_color(if icon.is_some() { p.accent } else { p.muted })
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |v, cx| v.toggle_sort(col_kind, cx));
                });
        if col_kind.is_numeric() {
            btn = btn.justify_end();
        } else {
            btn = btn.justify_start();
        }
        btn.child(div().min_w_0().truncate().child(label))
            .when_some(icon, |button, icon| {
                button.child(action_icon(icon, 12.0, p.accent))
            })
            .into_any_element()
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let Some(owner) = self.owner.upgrade() else {
            return div().id(("ds-placeholder", row_ix));
        };
        let ws = owner.read(cx);
        let Some(hit) = ws.items().get(row_ix) else {
            return div().id(("ds-placeholder", row_ix));
        };
        let key = hit.ref_key();
        let active_key = ws.active_preview_ref_key();
        let is_active = active_key.as_deref() == Some(key.as_str());
        let p = NeonTheme::current_palette(cx);
        let key_click = key.clone();
        let hit_dbl = hit.clone();

        div()
            .id(SharedString::from(format!("ds-row-{key}")))
            .aria_selected(is_active)
            .bg(if is_active { p.selected } else { p.surface })
            .cursor_pointer()
            .on_click(move |event, window, cx| {
                owner.update(cx, |v, cx| {
                    v.select_row_by_key(key_click.clone(), window, cx);
                    if event.click_count() >= 2 {
                        v.open_hit_in_analysis(&hit_dbl, cx);
                    }
                });
            })
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let ws = owner.read(cx);
        let Some(hit) = ws.items().get(row_ix) else {
            return div().into_any_element();
        };
        let locale = self.locale;
        let p = NeonTheme::current_palette(cx);

        let col = match self.columns[col_ix].kind {
            DecisionGridColumn::Select => {
                let key = hit.ref_key();
                let is_selected = ws.selected_keys().contains(&key);
                let at_limit = ws.selected_keys().len() >= POSITION_SELECTION_LIMIT;
                let key_cb = key.clone();
                let owner_cb = owner.clone();
                return div()
                    .size_full()
                    .h_flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        table_checkbox(SharedString::from(format!("ds-chk-{key}")))
                            .accessibility_label(I18n::t(locale, "decision-search", "selectRow"))
                            .checked(is_selected)
                            .disabled(at_limit && !is_selected)
                            .on_change(move |&checked, _, cx| {
                                owner_cb.update(cx, |v, cx| {
                                    v.toggle_selection(std::slice::from_ref(&key_cb), checked, cx);
                                });
                            }),
                    )
                    .into_any_element();
            }
            DecisionGridColumn::Data(k) => k,
        };

        let mut cell = div()
            .size_full()
            .h_flex()
            .items_center()
            .px(px(6.0))
            .text_table()
            .text_color(p.text)
            .overflow_hidden();
        if col.is_numeric() {
            cell = cell.justify_end().tabular_nums();
        }

        if ws.blind
            && matches!(
                col,
                DecisionTableColumn::Played
                    | DecisionTableColumn::Best
                    | DecisionTableColumn::Loss
                    | DecisionTableColumn::Theme
                    | DecisionTableColumn::GamePlan
            )
        {
            return cell.child("—").into_any_element();
        }
        match col {
            DecisionTableColumn::Dice => {
                cell = cell.child(if hit.kind == "checker" {
                    super::dice_label(&hit.position.dice)
                } else {
                    "—".to_owned()
                })
            }
            DecisionTableColumn::Match => {
                cell = cell.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(format!("{} – {}", hit.players[0], hit.players[1])),
                );
            }
            DecisionTableColumn::Move => {
                cell = cell.child(format!(
                    "{}.{}",
                    hit.reference.game_no, hit.reference.decision_no
                ));
            }
            DecisionTableColumn::Kind => {
                let lbl = match hit.mistake_kind.filter(|_| !ws.blind) {
                    Some(mk) => mistake_kind_label(locale, mk),
                    None => decision_kind_label(locale, &hit.kind),
                };
                cell = cell.child(div().min_w_0().truncate().child(lbl));
            }
            DecisionTableColumn::GamePlan => {
                cell = cell.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(game_plan_label(locale, hit.game_plan)),
                );
            }
            DecisionTableColumn::Theme => {
                let lbl = hit
                    .theme
                    .map(|t| checker_theme_label(locale, t))
                    .unwrap_or("—");
                cell = cell
                    .text_color(if hit.theme.is_some() { p.text } else { p.muted })
                    .child(div().min_w_0().truncate().child(lbl));
            }
            DecisionTableColumn::Score => {
                let text = format_compact_score(locale, hit);
                cell = cell.child(div().min_w_0().truncate().child(text));
            }
            DecisionTableColumn::Cube => {
                let text = format_compact_cube(locale, hit);
                cell = cell.child(div().min_w_0().truncate().child(text));
            }
            DecisionTableColumn::Played => {
                cell = cell.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(localize_decision(locale, &hit.played)),
                );
            }
            DecisionTableColumn::Best => {
                cell = cell.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(localize_decision(locale, &hit.best)),
                );
            }
            DecisionTableColumn::Loss => {
                let sev =
                    SeverityStyle::resolve(ws.error_thresholds().classify(hit.equity_loss), &p);
                cell = cell.child(super::loss_bar(hit.equity_loss, &sev)).child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(sev.bg)
                        .text_color(sev.fg)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format_decimal(locale, hit.equity_loss, 3, 3)),
                );
            }
            DecisionTableColumn::Source => {
                let (compact, full) = format_compact_source(hit);
                cell = cell.text_color(p.muted).child(
                    div()
                        .id(SharedString::from(format!("ds-src-{}", hit.ref_key())))
                        .min_w_0()
                        .truncate()
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(full.clone())
                                .build(window, cx)
                        })
                        .child(compact),
                );
            }
            DecisionTableColumn::PlayedOn => {
                let text = hit
                    .played_on
                    .as_deref()
                    .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
                    .map(|d| neondojo_i18n::format_naive_date_medium(locale, d))
                    .or_else(|| hit.played_on.clone())
                    .unwrap_or_else(|| "—".into());
                cell = cell
                    .text_color(p.muted)
                    .child(div().min_w_0().truncate().child(text));
            }
        }
        cell.into_any_element()
    }
}
