//! Dedicated `DataTable` host and delegate for `DecisionSearchView`.
//!
//! Mirrors `library::match_grid::MatchTableHost`: `TableState` is updated ONLY
//! on explicit state transitions (`sync_table`) — never inside `render()`.

use super::columns::DecisionTableColumn;
use super::decision_search::{DecisionSearchView, decision_kind_label};
use super::mistake_kind_label;
use crate::i18n::{LocaleGlobal, current_locale};
use crate::review::severity::SeverityStyle;
use crate::theme::{NeonTheme, NeonTypographyExt};
use crate::ui::icons::{ActionIconName, action_icon};
use gpui_kit::{
    App, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Subscription, TestSupportExt,
    WeakEntity, Window,
    base::StyledExt,
    component::{
        Sizable,
        table::{Column, ColumnSort, DataTable, TableDelegate, TableEvent, TableState},
    },
    div, px,
};
use neondojo::recurring_mistakes::LossDirection;
use neondojo_i18n::{I18n, Locale, Param, format_decimal, format_int, localize_decision};

#[derive(Clone, Copy, PartialEq, Eq)]
struct DecisionColumnSpec {
    kind: DecisionTableColumn,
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
        let row_count = self.table.read(cx).delegate().rows_count(cx);
        let target_h = ((row_count.max(1) * 34 + 34).clamp(160, 560)) as f32;

        div()
            .id("decision-search-table-scroll")
            .test_support()
            .v_flex()
            .w_full()
            .h(px(target_h))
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
        let columns: Vec<DecisionColumnSpec> = self
            .table_layout
            .visible_columns
            .iter()
            .copied()
            .map(|kind| DecisionColumnSpec {
                kind,
                width: self.table_layout.width_for(kind),
                sort: (kind == DecisionTableColumn::Loss).then_some(match self.direction {
                    LossDirection::Asc => ColumnSort::Ascending,
                    LossDirection::Desc => ColumnSort::Descending,
                }),
            })
            .collect();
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
                for (spec, width) in table.read(cx).delegate().columns.iter().zip(widths) {
                    let width = f32::from(*width).round() as u32;
                    if width != spec.width {
                        self.table_layout.set_width(spec.kind, width);
                    }
                }
                cx.notify();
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
        let mut col = Column::new(
            spec.kind.id(),
            I18n::t(self.locale, "decision-search", spec.kind.id()),
        )
        .p_0()
        .width(px(spec.width as f32))
        .min_width(px(48.0))
        .max_width(px(520.0))
        .resizable(true);
        col.sort = spec.sort;
        col
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        _: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        if self.columns[col_ix].kind == DecisionTableColumn::Loss {
            let _ = self.owner.update(cx, |v, cx| v.toggle_loss_sort(cx));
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
        let label = I18n::t(locale, "decision-search", spec.kind.id());

        if spec.kind == DecisionTableColumn::Loss {
            let owner = self.owner.clone();
            let icon = match spec.sort {
                Some(ColumnSort::Ascending) => ActionIconName::SortUp,
                _ => ActionIconName::SortDown,
            };
            return div()
                .id("ds-sort-loss")
                .test_support()
                .role(gpui_kit::Role::Button)
                .aria_label(label)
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
                .text_color(p.accent)
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |v, cx| v.toggle_loss_sort(cx));
                })
                .child(label)
                .child(action_icon(icon, 12.0, p.accent))
                .into_any_element();
        }

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .h_flex()
            .items_center()
            .px(px(6.0))
            .text_table_heading()
            .text_color(p.muted)
            .child(div().truncate().child(label))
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

        div()
            .id(SharedString::from(format!("ds-row-{key}")))
            .aria_selected(is_active)
            .bg(if is_active { p.selected } else { p.surface })
            .cursor_pointer()
            .on_click(move |_, window, cx| {
                owner.update(cx, |v, cx| {
                    v.select_row_by_key(key_click.clone(), window, cx);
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
        let col = self.columns[col_ix].kind;
        let locale = self.locale;
        let p = NeonTheme::current_palette(cx);

        let mut cell = div()
            .size_full()
            .h_flex()
            .items_center()
            .px(px(6.0))
            .text_table()
            .text_color(p.text)
            .overflow_hidden();
        if col.is_numeric() {
            cell = cell.tabular_nums();
        }

        match col {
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
                let lbl = match hit.mistake_kind {
                    Some(mk) => mistake_kind_label(locale, mk),
                    None => decision_kind_label(locale, &hit.kind),
                };
                cell = cell.child(div().min_w_0().truncate().child(lbl));
            }
            DecisionTableColumn::Score => {
                let base = match hit.away {
                    Some([own, opp]) => I18n::format(
                        locale,
                        "decision-search",
                        "scoreAway",
                        &[
                            ("own", Param::from(i64::from(own))),
                            ("opponent", Param::from(i64::from(opp))),
                        ],
                    ),
                    None => "—".into(),
                };
                let text = if hit.crawford {
                    format!("{base} · Crawford")
                } else {
                    base
                };
                cell = cell.child(div().min_w_0().truncate().child(text));
            }
            DecisionTableColumn::Cube => {
                let owner_str = hit
                    .cube_owner
                    .and_then(|o| hit.players.get(o as usize))
                    .map(|name| format!(" · {name}"))
                    .unwrap_or_default();
                cell = cell.child(div().min_w_0().truncate().child(format!(
                    "{}{owner_str}",
                    format_int(locale, i64::from(hit.cube_value))
                )));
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
                cell = cell.child(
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
                let txt = match &hit.depth {
                    Some(d) if !d.is_empty() => format!("{} · {d}", hit.engine),
                    _ => hit.engine.clone(),
                };
                cell = cell
                    .text_color(p.muted)
                    .child(div().min_w_0().truncate().child(txt));
            }
        }
        cell.into_any_element()
    }
}
