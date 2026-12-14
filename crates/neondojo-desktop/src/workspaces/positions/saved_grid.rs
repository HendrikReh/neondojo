//! Dedicated `DataTable` host and delegate for `SavedPositionsView`.
//!
//! Mirrors `library::match_grid::MatchTableHost`: `TableState` is updated ONLY
//! on explicit state transitions (`sync_table`) — never inside `render()`.

use super::columns::{POSITION_SELECTION_LIMIT, SavedPositionColumn, effective_sort_direction};
use super::saved_positions::{SavedPositionsView, sort_field_label};
use crate::i18n::{LocaleGlobal, current_locale};
use crate::review::severity::SeverityStyle;
use crate::theme::{NeonTheme, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::icons::{ActionIconName, action_icon};
use crate::ui::table_checkbox;
use gpui_kit::{
    App, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Subscription, TestSupportExt,
    WeakEntity, Window,
    base::StyledExt,
    component::{
        Disableable, Sizable,
        table::{Column, ColumnSort, DataTable, TableDelegate, TableEvent, TableState},
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::position_browser::{PositionBrowserDirection, PositionBrowserSort};
use neondojo_i18n::{I18n, Locale, Param, format_decimal, format_int, localize_decision};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
struct SavedColumnSpec {
    kind: SavedPositionColumn,
    width: u32,
}

pub(super) struct SavedPositionsGrid {
    owner: WeakEntity<SavedPositionsView>,
    columns: Vec<SavedColumnSpec>,
    sort: PositionBrowserSort,
    direction: PositionBrowserDirection,
    locale: Locale,
}

impl SavedPositionsGrid {
    pub(super) fn new(owner: WeakEntity<SavedPositionsView>, locale: Locale) -> Self {
        Self {
            owner,
            columns: Vec::new(),
            sort: PositionBrowserSort::default(),
            direction: PositionBrowserDirection::Desc,
            locale,
        }
    }
}

pub(super) struct SavedPositionsTableHost {
    table: Entity<TableState<SavedPositionsGrid>>,
    _subscriptions: Vec<Subscription>,
}

impl SavedPositionsTableHost {
    pub(super) fn new(
        table: Entity<TableState<SavedPositionsGrid>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub_table = cx.observe(&table, |_, _, cx| cx.notify());
        let sub_locale = cx.observe_global::<LocaleGlobal>(|_, cx| cx.notify());
        let sub_theme = cx.observe_global::<NeonTheme>(|_, cx| cx.notify());
        Self {
            table,
            _subscriptions: vec![sub_table, sub_locale, sub_theme],
        }
    }
}

impl Render for SavedPositionsTableHost {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);

        div()
            .id("saved-positions-table-scroll")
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
                    .with_size(px(36.0))
                    .header_row_height(px(32.0))
                    .accessibility_label(I18n::t(locale, "position-browser", "title"))
                    .bordered(false)
                    .stripe(false),
            )
    }
}

impl SavedPositionsView {
    pub(super) fn sync_table(&self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let sort = if self.blind {
            PositionBrowserSort::Match
        } else {
            self.definition.sort
        };
        let direction = effective_sort_direction(
            sort,
            if self.blind {
                None
            } else {
                self.definition.direction
            },
        );
        let columns: Vec<SavedColumnSpec> = self
            .table_layout
            .active_columns()
            .into_iter()
            .map(|kind| SavedColumnSpec {
                kind,
                width: self.table_layout.width_for(kind),
            })
            .collect();

        self.table_state.update(cx, |table, cx| {
            let delegate = table.delegate_mut();
            delegate.columns = columns;
            delegate.sort = sort;
            delegate.direction = direction;
            delegate.locale = locale;
            table.refresh(cx);
        });
        self.table_host.update(cx, |_, cx| cx.notify());
    }

    pub(super) fn on_table_event(
        &mut self,
        table: Entity<TableState<SavedPositionsGrid>>,
        event: &TableEvent,
        cx: &mut Context<Self>,
    ) {
        if let TableEvent::ColumnWidthsChanged(widths) = event {
            let mut changed = false;
            for (spec, width) in table.read(cx).delegate().columns.iter().zip(widths) {
                let width = f32::from(*width).round() as u32;
                if width != spec.width {
                    self.table_layout.set_width(spec.kind, width);
                    changed = true;
                }
            }
            if changed {
                self.persist_table_prefs(cx);
                cx.notify();
            }
        }
    }
}

impl TableDelegate for SavedPositionsGrid {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, cx: &App) -> usize {
        self.owner
            .upgrade()
            .map_or(0, |owner| owner.read(cx).items.len())
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let spec = self.columns[col_ix];
        let fixed = matches!(
            spec.kind,
            SavedPositionColumn::Select | SavedPositionColumn::Actions
        );
        let mut col = Column::new(spec.kind.id(), if fixed { "" } else { spec.kind.id() })
            .p_0()
            .width(px(if spec.kind == SavedPositionColumn::Actions {
                48.0
            } else {
                spec.width as f32
            }))
            .min_width(px(34.0))
            .max_width(px(if fixed { 52.0 } else { 520.0 }))
            .resizable(!fixed);
        if spec.kind.sort_keys().contains(&self.sort) {
            col.sort = Some(match self.direction {
                PositionBrowserDirection::Asc => ColumnSort::Ascending,
                PositionBrowserDirection::Desc => ColumnSort::Descending,
            });
        }
        col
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
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let ws = owner.read(cx);

        if spec.kind == SavedPositionColumn::Select {
            let page_ids: Vec<Uuid> = ws.items.iter().map(|h| h.position.id).collect();
            let selected_on_page = page_ids
                .iter()
                .filter(|id| ws.selected_ids().contains(id))
                .count();
            let all_on_page_selected = !page_ids.is_empty() && selected_on_page == page_ids.len();
            let at_limit = ws.selected_ids().len() >= POSITION_SELECTION_LIMIT;
            return div()
                .size_full()
                .h_flex()
                .items_center()
                .justify_center()
                .child(
                    table_checkbox("saved-select-page-checkbox")
                        .accessibility_label(I18n::t(locale, "position-browser", "selectPage"))
                        .checked(all_on_page_selected)
                        .indeterminate(selected_on_page > 0 && !all_on_page_selected)
                        .disabled(page_ids.is_empty() || (at_limit && !all_on_page_selected))
                        .on_change(move |&checked, _, cx| {
                            owner.update(cx, |view, cx| {
                                view.toggle_selection(&page_ids, checked, cx);
                            });
                        }),
                )
                .into_any_element();
        }

        if spec.kind == SavedPositionColumn::Actions {
            return div()
                .id("saved-th-actions")
                .size_full()
                .h_flex()
                .items_center()
                .px(px(6.0))
                .aria_label(I18n::t(locale, "library", "actions"))
                .into_any_element();
        }

        let mut sort_buttons = div()
            .size_full()
            .h_flex()
            .items_center()
            .when(spec.kind.is_numeric(), |d| d.justify_end())
            .gap(px(4.0))
            .px(px(6.0))
            .text_table_heading()
            .text_color(p.muted);

        for (i, &sort_key) in spec.kind.sort_keys().iter().enumerate() {
            if i > 0 {
                sort_buttons = sort_buttons.child(div().text_color(p.muted).child("/"));
            }
            let is_active_sort = self.sort == sort_key;
            let owner_sort = owner.clone();
            let label = sort_field_label(locale, sort_key);
            if ws.blind {
                sort_buttons = sort_buttons.child(label);
                continue;
            }
            sort_buttons = sort_buttons.child(
                gpui_kit::base::Button::new(SharedString::from(format!("saved-sort-{sort_key:?}")))
                    .accessibility_label(label)
                    .tab_index(0)
                    .focus_visible(move |s| s.border_2().border_color(p.accent).rounded(px(4.0)))
                    .h_flex()
                    .items_center()
                    .gap(px(3.0))
                    .cursor_pointer()
                    .text_color(if is_active_sort { p.accent } else { p.muted })
                    .on_click(move |_, _, cx| {
                        owner_sort.update(cx, |v, cx| v.apply_sort(sort_key, cx));
                    })
                    .child(label)
                    .when(is_active_sort, |this| {
                        let icon = match self.direction {
                            PositionBrowserDirection::Asc => ActionIconName::SortUp,
                            PositionBrowserDirection::Desc => ActionIconName::SortDown,
                        };
                        this.child(action_icon(icon, 12.0, p.accent))
                    }),
            );
        }

        sort_buttons.into_any_element()
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let Some(owner) = self.owner.upgrade() else {
            return div().id(("saved-placeholder", row_ix));
        };
        let ws = owner.read(cx);
        let Some(hit) = ws.items.get(row_ix) else {
            return div().id(("saved-placeholder", row_ix));
        };
        let hit_id = hit.position.id;
        let hit_match_id = hit.position.match_uuid;
        let hit_game_no = hit.position.game_no;
        let is_selected = ws.selected_ids().contains(&hit_id);
        let is_preview = ws.active_preview_id() == Some(hit_id);
        let p = NeonTheme::current_palette(cx);

        div()
            .id(SharedString::from(format!("saved-row-{hit_id}")))
            .aria_selected(is_selected)
            .bg(if is_preview { p.selected } else { p.surface })
            .cursor_pointer()
            .on_click(move |event, window, cx| {
                owner.update(cx, |v, cx| {
                    v.select_preview_row(hit_id, window, cx);
                    if event.click_count() >= 2 {
                        v.emit_open_position_for_grid(hit_match_id, hit_game_no, hit_id, cx);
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
        let Some(hit) = ws.items.get(row_ix) else {
            return div().into_any_element();
        };
        let col = self.columns[col_ix].kind;
        let locale = self.locale;
        let p = NeonTheme::current_palette(cx);
        let hit_id = hit.position.id;
        let player = if hit.position.player == 0 {
            &hit.match_info.white
        } else {
            &hit.match_info.black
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
                SavedPositionColumn::Loss
                    | SavedPositionColumn::PlayedMove
                    | SavedPositionColumn::Decks
                    | SavedPositionColumn::Notes
            )
        {
            return cell.child("—").into_any_element();
        }
        match col {
            SavedPositionColumn::Select => {
                let is_selected = ws.selected_ids().contains(&hit_id);
                let at_limit = ws.selected_ids().len() >= POSITION_SELECTION_LIMIT;
                let checkbox = table_checkbox(SharedString::from(format!("saved-chk-{hit_id}")))
                    .accessibility_label(I18n::format(
                        locale,
                        "position-browser",
                        "selectRow",
                        &[
                            ("game", Param::from(i64::from(hit.position.game_no))),
                            ("ply", Param::from(i64::from(hit.position.ply))),
                            ("player", Param::from(player.as_str())),
                        ],
                    ))
                    .checked(is_selected)
                    .disabled(at_limit && !is_selected)
                    .on_change(move |&checked, _, cx| {
                        owner.update(cx, |view, cx| {
                            view.toggle_selection(&[hit_id], checked, cx);
                        });
                    });
                return div()
                    .id(SharedString::from(format!("saved-select-cell-{hit_id}")))
                    .size_full()
                    .h_flex()
                    .items_center()
                    .justify_center()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(checkbox)
                    .into_any_element();
            }
            SavedPositionColumn::Origin => {
                let label = format!("#{} · {}", hit.match_no, hit.display_name);
                cell = cell.child(div().min_w_0().truncate().child(label));
            }
            SavedPositionColumn::Database => {
                cell = cell.child(div().min_w_0().truncate().child(hit.database_name.clone()));
            }
            SavedPositionColumn::Game => {
                cell = cell.child(format_int(locale, i64::from(hit.position.game_no)));
            }
            SavedPositionColumn::Ply => {
                cell = cell.child(format_int(locale, i64::from(hit.position.ply)));
            }
            SavedPositionColumn::Player => {
                cell = cell.child(div().min_w_0().truncate().child(player.clone()));
            }
            SavedPositionColumn::Opponent => {
                let name = if hit.position.player == 0 {
                    &hit.match_info.black
                } else {
                    &hit.match_info.white
                };
                cell = cell.child(div().min_w_0().truncate().child(name.clone()));
            }
            SavedPositionColumn::Dice => {
                let dice_str = if hit.position.dice.len() >= 2 {
                    format!("{}-{}", hit.position.dice[0], hit.position.dice[1])
                } else {
                    "—".into()
                };
                cell = cell.child(dice_str);
            }
            SavedPositionColumn::Score => {
                let score = match (hit.white_score, hit.black_score) {
                    (Some(w), Some(b)) => format!(
                        "{w}–{b}{}",
                        if hit.crawford == Some(true) { " C" } else { "" }
                    ),
                    _ => "—".into(),
                };
                cell = cell.child(score);
            }
            SavedPositionColumn::Cube => {
                let cube = hit
                    .cube_value
                    .map(|v| format_int(locale, i64::from(v)))
                    .unwrap_or_else(|| "—".into());
                cell = cell.child(cube);
            }
            SavedPositionColumn::PlayedMove => {
                let mv = if hit.position.notation.trim().is_empty() {
                    "—".into()
                } else {
                    localize_decision(locale, &hit.position.notation)
                };
                cell = cell.child(div().min_w_0().truncate().child(mv));
            }
            SavedPositionColumn::Loss => {
                if let Some(ne) = &hit.native_error {
                    let sev = SeverityStyle::resolve(ne.severity, &p);
                    cell = cell
                        .gap(px(4.0))
                        .child(super::loss_bar(ne.equity_loss, &sev))
                        .child(
                            div()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(sev.bg)
                                .text_color(sev.fg)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format_decimal(locale, ne.equity_loss, 3, 3)),
                        );
                } else {
                    cell = cell.text_color(p.muted).child(I18n::t(
                        locale,
                        "position-browser",
                        "nativeUnknown",
                    ));
                }
            }
            SavedPositionColumn::Decks => {
                let txt = if hit.decks.is_empty() {
                    "—".into()
                } else {
                    hit.decks
                        .iter()
                        .map(|d| d.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                cell = cell.child(div().min_w_0().truncate().child(txt));
            }
            SavedPositionColumn::Notes => {
                let mut parts = Vec::new();
                if !hit.tags.is_empty() {
                    parts.push(hit.tags.join(", "));
                }
                if let Some(note) = hit
                    .notes
                    .iter()
                    .find(|n| !n.comment_excerpt.trim().is_empty())
                {
                    parts.push(note.comment_excerpt.clone());
                }
                let txt = if parts.is_empty() {
                    "—".into()
                } else {
                    parts.join(" · ")
                };
                cell = cell.child(div().min_w_0().truncate().child(txt));
            }
            SavedPositionColumn::Actions => {
                let match_id = hit.position.match_uuid;
                let game_no = hit.position.game_no;
                cell = cell.justify_center().gap(px(4.0)).child(
                    ActionButton::new(SharedString::from(format!("saved-open-{hit_id}")))
                        .icon(ActionIconName::Analysis)
                        .tooltip(I18n::t(locale, "position-browser", "openAnalysis"))
                        .dense_nav()
                        .palette(p)
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            owner.update(cx, |v, cx| {
                                v.emit_open_position_for_grid(match_id, game_no, hit_id, cx);
                            });
                        }),
                );
            }
        }
        cell.into_any_element()
    }
}
