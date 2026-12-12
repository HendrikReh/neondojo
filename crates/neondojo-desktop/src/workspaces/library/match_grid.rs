//! Virtualized match rows depend only on the displayed page, selection and job status.
use super::LibraryWorkspace;
use super::state::BulkAnalysisTracker;
use super::state::{
    LibraryDataColumn, MAX_COLUMN_WIDTH, OccurrenceColumn, SortDirection, can_show_match_pr,
    clone_database_match, database_display_name, format_library_analysis_status, format_match_date,
    format_play_mode, format_pr, format_utc_date, has_pr_warning, library_row_key, row_open_event,
};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::icons::{ActionIconName, action_icon};
use crate::ui::table_checkbox;
use crate::ui::tags::{tag_badge, tag_color};
use gpui_kit::component::Sizable;
use gpui_kit::{
    App, AppContext, Context, Div, ElementId, Entity, FontWeight, Hsla, InteractiveElement,
    IntoElement, ParentElement, SharedString, Stateful, StatefulInteractiveElement, Styled,
    TestSupportExt, WeakEntity, Window,
    base::StyledExt,
    component::{
        Disableable,
        checkbox::Checkbox,
        table::{Column, ColumnSort, TableDelegate, TableEvent, TableState},
        tooltip::Tooltip,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::{
    annotations::AnnotationTagStyle,
    databases::{Database, DatabaseMatch},
};
use neondojo_i18n::{I18n, Locale, Param};
use std::{collections::HashSet, rc::Rc};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MatchColumn {
    Select,
    Occurrence(OccurrenceColumn),
    Data(LibraryDataColumn),
}

impl MatchColumn {
    fn id(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::Occurrence(col) => col.id(),
            Self::Data(col) => col.id(),
        }
    }

    fn label(self, locale: Locale) -> String {
        match self {
            Self::Select => I18n::t(locale, "library", "selection").into(),
            Self::Occurrence(col) => col.label(locale).into(),
            Self::Data(col) => col.picker_label(locale),
        }
    }

    fn sort_key(self) -> Option<&'static str> {
        match self {
            Self::Select => None,
            Self::Occurrence(col) => Some(col.sort_key()),
            Self::Data(col) => col.sort_key(),
        }
    }

    fn min_width(self) -> u32 {
        match self {
            Self::Select => 34,
            Self::Occurrence(col) => col.min_width(),
            Self::Data(col) => col.min_width(),
        }
    }

    fn width(self, ws: &LibraryWorkspace) -> u32 {
        match self {
            Self::Select => ws.columns.selection_width(),
            Self::Occurrence(col) => ws.columns.width_of_occurrence(col),
            Self::Data(col) => ws.columns.width_of(col),
        }
    }

    fn opens_match(self, ws: &MatchRows) -> bool {
        match self {
            Self::Data(LibraryDataColumn::White) | Self::Occurrence(OccurrenceColumn::Move) => true,
            Self::Data(LibraryDataColumn::Black) => !ws.white_visible,
            _ => false,
        }
    }

    fn text(self, ws: &MatchRows, item: &DatabaseMatch, locale: Locale) -> String {
        use LibraryDataColumn as Data;
        match self {
            Self::Select => select_match_label(item, locale),
            Self::Occurrence(OccurrenceColumn::Database) => item
                .occurrence
                .as_ref()
                .map(|o| o.database_name.clone())
                .or_else(|| {
                    ws.databases
                        .iter()
                        .find(|db| db.id == item.database_id)
                        .map(|db| database_display_name(db, locale))
                })
                .unwrap_or_else(|| "—".into()),
            Self::Occurrence(col) => item
                .occurrence
                .as_ref()
                .map(|o| {
                    if col == OccurrenceColumn::Game {
                        o.game_no
                    } else {
                        o.move_no
                    }
                    .to_string()
                })
                .unwrap_or_else(|| "—".into()),
            Self::Data(Data::Id) => item.match_no.to_string(),
            Self::Data(col @ (Data::White | Data::Black)) => {
                let player = if col == Data::White {
                    &item.white
                } else {
                    &item.black
                };
                if self.opens_match(ws)
                    && !item.display_name.trim().is_empty()
                    && item.display_name != item.filename
                {
                    format!("{player} · {}", item.display_name)
                } else {
                    player.clone()
                }
            }
            Self::Data(col @ (Data::WhitePr | Data::BlackPr)) => {
                format_pr(pr_value(item, col), locale)
            }
            Self::Data(Data::PlayMode) => item
                .play_mode
                .map(|mode| format_play_mode(mode, item.play_assisted, locale))
                .unwrap_or_else(|| "—".into()),
            Self::Data(Data::MatchLength) => {
                if item.match_length > 0 {
                    item.match_length.to_string()
                } else {
                    "M".into()
                }
            }
            Self::Data(Data::Score) => match (item.white_score, item.black_score) {
                (Some(w), Some(b)) => format!("{w}–{b}"),
                _ => "n/a".into(),
            },
            Self::Data(Data::PlayedAt) => format_match_date(item.played_on),
            Self::Data(Data::CreatedAt) => format_utc_date(item.created_at),
            Self::Data(Data::Tournament) => item.tournament.clone().unwrap_or_else(|| "—".into()),
            Self::Data(Data::Place) => item.place.clone().unwrap_or_else(|| "—".into()),
            Self::Data(Data::PositionCount) => item.position_count.to_string(),
            Self::Data(Data::AnalysisStatus) => {
                let stored = item.analysis_status.as_deref();
                let mut labels = Vec::new();
                let mut includes_stored_status = false;
                for job in ws.bulk_tracker.jobs_for_match(item.id) {
                    if stored == Some("completed") && job.status == "completed" {
                        continue;
                    }
                    includes_stored_status |= Some(job.status.as_str()) == stored;
                    let status = format_library_analysis_status(Some(&job.status), locale);
                    let progress = if job.status == "running" {
                        let percent = neondojo_i18n::format_percent(
                            locale,
                            f64::from(job.progress) / 100.,
                            0,
                        );
                        format!("{status} · {percent}")
                    } else {
                        status.to_owned()
                    };
                    labels.push(I18n::format(
                        locale,
                        "library",
                        "batchRowProgress",
                        &[("progress", progress.into())],
                    ));
                }
                if labels.is_empty() {
                    return format_library_analysis_status(stored, locale).into();
                }
                if !includes_stored_status && stored.is_some() {
                    labels.push(format_library_analysis_status(stored, locale).into());
                }
                labels.join(" / ")
            }
            Self::Data(Data::Tags) => item.tags.join(", "),
            Self::Data(Data::Comment) => item.comment.clone(),
        }
    }
}

fn analysis_status_text_color<'a>(
    p: &NeonPalette,
    stored: Option<&str>,
    batch_statuses: impl Iterator<Item = &'a str>,
) -> Hsla {
    let mut batch_statuses = batch_statuses.peekable();
    let has_batch_job = batch_statuses.peek().is_some();
    if batch_statuses.any(|status| status == "failed") {
        return p.danger_text;
    }
    match stored {
        Some("completed") => p.success_text,
        Some("imported") => p.info_text,
        Some("running" | "queued") => p.accent,
        Some("partial") => p.warning_text,
        Some("failed") => p.danger_text,
        None if !has_batch_job => p.bad_text,
        _ => p.muted,
    }
}

fn select_match_label(item: &DatabaseMatch, locale: Locale) -> String {
    I18n::format(
        locale,
        "library",
        "selectMatch",
        &[("name", item.display_name.as_str().into())],
    )
}

fn pr_value(item: &DatabaseMatch, col: LibraryDataColumn) -> Option<f64> {
    if !can_show_match_pr(item) {
        return None;
    }
    if col == LibraryDataColumn::WhitePr {
        item.white_pr
    } else {
        item.black_pr
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ColumnSpec {
    kind: MatchColumn,
    width: u32,
    sort: Option<ColumnSort>,
}

/// The workspace and delegate share immutable pages. Filter drafts are not table inputs.
#[derive(Default)]
struct MatchRows {
    matches: Rc<[DatabaseMatch]>,
    tag_styles: Rc<[AnnotationTagStyle]>,
    databases: Rc<Vec<Database>>,
    selected: HashSet<Uuid>,
    at_cap: bool,
    white_visible: bool,
    loading_matches: bool,
    bulk_tracker: BulkAnalysisTracker,
}

impl MatchRows {
    fn is_current(&self, ws: &LibraryWorkspace) -> bool {
        Rc::ptr_eq(&self.matches, &ws.matches)
            && Rc::ptr_eq(&self.tag_styles, &ws.tag_styles)
            && Rc::ptr_eq(&self.databases, &ws.databases)
            && self.loading_matches == ws.loading_matches
            && self.white_visible == ws.columns.is_visible(LibraryDataColumn::White)
            && self.selected.len() == ws.selection.len()
            && ws
                .selection
                .items()
                .iter()
                .all(|m| self.selected.contains(&m.id))
            && self.bulk_tracker == ws.bulk_tracker
    }

    fn from_workspace(ws: &LibraryWorkspace) -> Self {
        Self {
            matches: ws.matches.clone(),
            tag_styles: ws.tag_styles.clone(),
            databases: ws.databases.clone(),
            selected: ws.selection.items().iter().map(|m| m.id).collect(),
            at_cap: ws.selection.is_at_cap(),
            white_visible: ws.columns.is_visible(LibraryDataColumn::White),
            loading_matches: ws.loading_matches,
            bulk_tracker: ws.bulk_tracker.clone(),
        }
    }
}

pub(super) struct MatchGrid {
    #[cfg(test)]
    pub(super) rendered_cells: usize,
    rows: MatchRows,
    owner: WeakEntity<LibraryWorkspace>,
    columns: Vec<ColumnSpec>,
    locale: Locale,
}

impl MatchGrid {
    pub(super) fn new_table(
        window: &mut Window,
        cx: &mut Context<LibraryWorkspace>,
    ) -> Entity<TableState<Self>> {
        let delegate = Self {
            #[cfg(test)]
            rendered_cells: 0,
            rows: MatchRows::default(),
            owner: cx.weak_entity(),
            columns: Vec::new(),
            locale: crate::i18n::current_locale(cx),
        };
        cx.new(|cx| {
            TableState::new(delegate, window, cx)
                .row_selectable(false)
                .col_selectable(false)
                .col_movable(false)
        })
    }
}

/// Dedicated child view hosting `DataTable<MatchGrid>` so filter keystrokes in
/// `LibraryWorkspace` never invoke `DataTable::render` (and its `written_at` stamp)
/// under `gpui-fast`.
pub(super) struct MatchTableHost {
    match_table: Entity<TableState<MatchGrid>>,
    _subscriptions: Vec<gpui_kit::Subscription>,
}

impl MatchTableHost {
    pub(super) fn new(match_table: Entity<TableState<MatchGrid>>, cx: &mut Context<Self>) -> Self {
        let sub_table = cx.observe(&match_table, |_, _, cx| cx.notify());
        let sub_locale = cx.observe_global::<crate::i18n::LocaleGlobal>(|_, cx| cx.notify());
        let sub_theme = cx.observe_global::<NeonTheme>(|_, cx| cx.notify());
        Self {
            match_table,
            _subscriptions: vec![sub_table, sub_locale, sub_theme],
        }
    }
}

impl gpui_kit::Render for MatchTableHost {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = crate::i18n::current_locale(cx);
        div()
            .id("library-table-scroll-container")
            .test_support()
            .v_flex()
            .size_full()
            .min_h(px(0.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .overflow_hidden()
            .child(
                gpui_kit::component::table::DataTable::new(&self.match_table)
                    // Keep the last row's checkbox center above the overlay scrollbar.
                    .with_size(px(36.0))
                    .header_row_height(px(32.0))
                    .accessibility_label(I18n::t(locale, "workspace", "database"))
                    .bordered(false)
                    .stripe(true),
            )
    }
}

impl LibraryWorkspace {
    pub(super) fn sync_match_rows(&self, cx: &mut Context<Self>) {
        if !self.match_table.read(cx).delegate().rows.is_current(self) {
            self.match_table.update(cx, |table, cx| {
                table.delegate_mut().rows = MatchRows::from_workspace(self);
                cx.notify();
            });
        }
    }

    pub(super) fn sync_match_table(&self, locale: Locale, cx: &mut Context<Self>) {
        self.sync_match_rows(cx);
        let occurrence_cols = OccurrenceColumn::ALL
            .iter()
            .copied()
            .filter(|_| self.filters.has_position_filter())
            .map(MatchColumn::Occurrence);
        let columns: Vec<_> = occurrence_cols
            .chain([MatchColumn::Select])
            .chain(
                self.columns
                    .ordered_visible()
                    .into_iter()
                    .map(MatchColumn::Data),
            )
            .map(|kind| ColumnSpec {
                kind,
                width: kind.width(self),
                sort: kind.sort_key().map(|key| {
                    if self.sort != key {
                        ColumnSort::Default
                    } else if self.direction == SortDirection::Asc {
                        ColumnSort::Ascending
                    } else {
                        ColumnSort::Descending
                    }
                }),
            })
            .collect();
        self.match_table.update(cx, |table, cx| {
            let delegate = table.delegate_mut();
            if columns != delegate.columns || locale != delegate.locale {
                delegate.columns = columns;
                delegate.locale = locale;
                table.refresh(cx);
            }
        });
    }

    pub(super) fn on_match_table_event(
        &mut self,
        table: Entity<TableState<MatchGrid>>,
        event: &TableEvent,
        cx: &mut Context<Self>,
    ) {
        if let TableEvent::ColumnWidthsChanged(widths) = event {
            for (spec, width) in table.read(cx).delegate().columns.iter().zip(widths) {
                let width = f32::from(*width).round() as u32;
                if width != spec.width {
                    self.columns
                        .set_width(spec.kind.id(), spec.kind.min_width(), width);
                }
            }
            self.persist_library_prefs(cx);
            cx.notify();
        }
    }

    pub(super) fn match_row_checkbox(
        &self,
        id: impl Into<ElementId>,
        item: &DatabaseMatch,
        locale: Locale,
        owner: &Entity<Self>,
    ) -> Checkbox {
        match_row_checkbox(
            id,
            item,
            None,
            locale,
            owner,
            self.selection.contains(item.id),
            self.selection.is_at_cap(),
        )
    }
}

fn match_row_checkbox(
    id: impl Into<ElementId>,
    item: &DatabaseMatch,
    row_ix: Option<usize>,
    locale: Locale,
    owner: &Entity<LibraryWorkspace>,
    checked: bool,
    at_cap: bool,
) -> Checkbox {
    let label = select_match_label(item, locale);
    let item = clone_database_match(item);
    let owner = owner.clone();
    table_checkbox(id)
        .accessibility_label(label)
        .checked(checked)
        .disabled(!checked && at_cap)
        .on_change(move |checked, _, cx| {
            owner.update(cx, |ws, cx| {
                let show_toolbar = *checked && ws.selection.is_empty();
                ws.selection.set_many(std::slice::from_ref(&item), *checked);
                ws.sync_match_rows(cx);
                if show_toolbar && let Some(row_ix) = row_ix {
                    ws.match_table
                        .update(cx, |table, cx| table.scroll_to_row(row_ix, cx));
                }
                cx.notify();
            })
        })
}

impl TableDelegate for MatchGrid {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.matches.len()
    }

    fn loading(&self, _: &App) -> bool {
        self.rows.loading_matches && self.rows.matches.is_empty()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let spec = self.columns[col_ix];
        let mut col = Column::new(spec.kind.id(), spec.kind.label(self.locale))
            .p_0()
            .width(px(spec.width as f32))
            .min_width(px(spec.kind.min_width() as f32))
            .max_width(px(MAX_COLUMN_WIDTH as f32))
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
        if let Some(key) = self.columns[col_ix].kind.sort_key() {
            let _ = self.owner.update(cx, |ws, cx| ws.toggle_sort(key, cx));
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
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let ws = &self.rows;
        if spec.kind == MatchColumn::Select {
            let any = ws.matches.iter().any(|m| ws.selected.contains(&m.id));
            let all = any && ws.matches.iter().all(|m| ws.selected.contains(&m.id));
            return div()
                .size_full()
                .h_flex()
                .justify_center()
                .items_center()
                .child(
                    table_checkbox("library-select-all-checkbox")
                        .accessibility_label(I18n::t(locale, "library", "selectAll"))
                        .checked(all)
                        .indeterminate(any && !all)
                        .disabled(ws.loading_matches || ws.matches.is_empty())
                        .on_change(move |checked, _, cx| {
                            owner.update(cx, |ws, cx| {
                                ws.selection.set_many(&ws.matches, *checked);
                                ws.sync_match_rows(cx);
                                cx.notify();
                            })
                        }),
                )
                .into_any_element();
        }

        let p = NeonTheme::current_palette(cx);
        let tip = spec.kind.label(locale);
        let label = match spec.kind {
            MatchColumn::Data(data) => data.header_label(locale),
            _ => tip.clone(),
        };
        let id = SharedString::from(format!("library-th-{}", spec.kind.id()));
        let content = div()
            .size_full()
            .h_flex()
            .items_center()
            .pl(px(6.0))
            .text_table_heading()
            .text_color(
                if matches!(
                    spec.sort,
                    Some(ColumnSort::Descending | ColumnSort::Ascending)
                ) {
                    p.accent
                } else {
                    p.muted
                },
            )
            .child(div().truncate().child(label));
        if let Some(key) = spec.kind.sort_key() {
            gpui_kit::base::Button::new(id)
                .size_full()
                .accessibility_label(I18n::format(
                    locale,
                    "library",
                    "sortColumn",
                    &[("column", tip.clone().into())],
                ))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .cursor_pointer()
                .on_click(move |_, _, cx| owner.update(cx, |ws, cx| ws.toggle_sort(key, cx)))
                .child(content)
                .into_any_element()
        } else {
            content
                .id(id)
                .test_support()
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .into_any_element()
        }
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let ws = &self.rows;
        // DataTable also asks for empty rows to fill the space below a short page.
        let Some(item) = ws.matches.get(row_ix) else {
            return div().id(("library-placeholder", row_ix));
        };
        div()
            .id(SharedString::from(format!(
                "library-row-{}",
                library_row_key(item)
            )))
            .when(ws.selected.contains(&item.id), |row| {
                row.bg(NeonTheme::current_palette(cx).selected)
            })
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, _: &App) -> Option<SharedString> {
        let ws = &self.rows;
        Some(
            self.columns[col_ix]
                .kind
                .text(ws, ws.matches.get(row_ix)?, self.locale)
                .into(),
        )
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        #[cfg(test)]
        {
            self.rendered_cells += 1;
        }
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let ws = &self.rows;
        let Some(item) = ws.matches.get(row_ix) else {
            return div().into_any_element();
        };
        let kind = self.columns[col_ix].kind;
        let locale = self.locale;
        let p = NeonTheme::current_palette(cx);
        let base = || {
            div()
                .size_full()
                .h_flex()
                .items_center()
                .gap(px(4.0))
                .px(px(8.0))
                .text_table()
                .overflow_hidden()
        };

        if kind == MatchColumn::Select {
            let id = SharedString::from(format!("library-row-check-{}", library_row_key(item)));
            return div()
                .size_full()
                .h_flex()
                .items_center()
                .justify_center()
                .child(match_row_checkbox(
                    id,
                    item,
                    Some(row_ix),
                    locale,
                    &owner,
                    ws.selected.contains(&item.id),
                    ws.at_cap,
                ))
                .into_any_element();
        }
        if kind == MatchColumn::Data(LibraryDataColumn::Tags) {
            return base()
                .children(
                    item.tags
                        .iter()
                        .take(4)
                        .map(|tag| tag_badge(tag, tag_color(&ws.tag_styles, tag), p)),
                )
                .when(item.tags.len() > 4, |el| {
                    el.child(
                        div()
                            .text_micro()
                            .text_color(p.muted)
                            .child(format!("+{}", item.tags.len() - 4)),
                    )
                })
                .into_any_element();
        }
        if kind == MatchColumn::Data(LibraryDataColumn::AnalysisStatus) {
            let label = kind.text(ws, item, locale);
            return base()
                .id(SharedString::from(format!(
                    "library-row-{}-status",
                    library_row_key(item)
                )))
                .aria_label(label.clone())
                .test_support()
                .text_color(analysis_status_text_color(
                    &p,
                    item.analysis_status.as_deref(),
                    ws.bulk_tracker
                        .jobs_for_match(item.id)
                        .map(|job| job.status.as_str()),
                ))
                .child(div().min_w_0().truncate().child(label.clone()))
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .into_any_element();
        }
        let text = div()
            .min_w_0()
            .truncate()
            .child(kind.text(ws, item, locale));
        if kind.opens_match(ws) {
            let event = row_open_event(item);
            let prefix = if kind == MatchColumn::Occurrence(OccurrenceColumn::Move) {
                "library-occ-open"
            } else {
                "library-row-open"
            };
            return gpui_kit::base::Button::new(SharedString::from(format!(
                "{prefix}-{}",
                library_row_key(item)
            )))
            .size_full()
            .justify_start()
            .px(px(8.0))
            .text_table()
            .overflow_hidden()
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.accent)
            .cursor_pointer()
            .hover(move |s| s.text_color(p.accent_hover))
            .on_click(move |_, _, cx| owner.update(cx, |_, cx| cx.emit(event.clone())))
            .child(text)
            .into_any_element();
        }
        if kind == MatchColumn::Data(LibraryDataColumn::Black) && !item.black.trim().is_empty() {
            let player_name = item.black.clone();
            return gpui_kit::base::Button::new(SharedString::from(format!(
                "library-row-player-black-{}",
                library_row_key(item)
            )))
            .size_full()
            .justify_start()
            .px(px(8.0))
            .text_table()
            .overflow_hidden()
            .text_color(p.text)
            .cursor_pointer()
            .hover(move |s| s.text_color(p.accent))
            .on_click(move |_, _, cx| {
                let name = player_name.clone();
                owner.update(cx, |_, cx| {
                    crate::events::open_player_by_name(name, None, false, cx);
                });
            })
            .child(text)
            .into_any_element();
        }

        use LibraryDataColumn as Data;
        let color = match kind {
            MatchColumn::Data(col @ (Data::WhitePr | Data::BlackPr))
                if pr_value(item, col).is_some() =>
            {
                p.text
            }
            MatchColumn::Data(Data::PlayMode) if item.play_mode.is_some() => p.text,
            MatchColumn::Data(Data::Black | Data::MatchLength | Data::Score)
            | MatchColumn::Occurrence(OccurrenceColumn::Database) => p.text,
            _ => p.muted,
        };

        let is_pr = matches!(kind, MatchColumn::Data(Data::WhitePr | Data::BlackPr));
        let manual_pr = can_show_match_pr(item)
            && match kind {
                MatchColumn::Data(Data::WhitePr) => item.white_pr_override.is_some(),
                MatchColumn::Data(Data::BlackPr) => item.black_pr_override.is_some(),
                _ => false,
            };
        let text = if manual_pr {
            let tip = I18n::t(locale, "library", "manualPr");
            text.id(SharedString::from(format!(
                "library-manual-pr-{}-{}",
                library_row_key(item),
                kind.id()
            )))
            .aria_label(format!("{} ({tip})", kind.text(ws, item, locale)))
            .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
            .into_any_element()
        } else {
            text.into_any_element()
        };
        base()
            .text_color(if manual_pr { p.accent } else { color })
            .child(text)
            .when(
                is_pr && has_pr_warning(item) && (!manual_pr || item.import_warning_count > 0),
                |el| {
                    let tip = if item.import_warning_count > 0 {
                        I18n::format(
                            locale,
                            "library",
                            "importNotesCount",
                            &[("count", Param::from(item.import_warning_count as i64))],
                        )
                    } else {
                        I18n::t(locale, "library", "partial").into()
                    };
                    el.child(
                        div()
                            .id(SharedString::from(format!(
                                "library-pr-warn-{}-{}",
                                library_row_key(item),
                                kind.id()
                            )))
                            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                            .child(action_icon(ActionIconName::Warning, 12.0, p.warning_text)),
                    )
                },
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{NeonPaletteId, ResolvedMode, RgbHex};
    use gpui_kit::Rgba;

    #[test]
    fn analysis_status_colors_distinguish_results_on_match_rows() {
        for &id in NeonPaletteId::ALL {
            for &mode in ResolvedMode::ALL {
                let p = NeonPalette::resolve(id, mode);
                let completed =
                    analysis_status_text_color(&p, Some("completed"), std::iter::empty());
                let imported = analysis_status_text_color(&p, Some("imported"), std::iter::empty());
                let not_analysed = analysis_status_text_color(&p, None, std::iter::empty());
                assert_eq!(completed, p.success_text);
                assert_ne!(
                    imported, p.muted,
                    "{id:?} {mode:?} Imported needs a distinct color"
                );
                assert_eq!(not_analysed, p.bad_text);
                assert_eq!(
                    analysis_status_text_color(&p, Some("missing"), std::iter::empty()),
                    p.muted
                );
                assert_eq!(
                    analysis_status_text_color(&p, None, ["running"].into_iter()),
                    p.muted
                );
                for status in [None, Some("imported"), Some("completed")] {
                    assert_eq!(
                        analysis_status_text_color(&p, status, ["running", "failed"].into_iter()),
                        p.danger_text,
                    );
                }

                let imported_rgb = RgbHex(u32::from(Rgba::from(imported)) >> 8);
                let (r, g, b) = imported_rgb.channels();
                assert!(b > g && g > r, "{id:?} {mode:?} Imported must use blue");
                let not_analysed_rgb = RgbHex(u32::from(Rgba::from(not_analysed)) >> 8);
                for (status, color) in [
                    ("Imported", imported_rgb),
                    ("Not analysed", not_analysed_rgb),
                ] {
                    for background in [p.surface_hex, p.surface_alt_hex, p.selected_hex] {
                        let ratio = color.contrast_ratio(background);
                        assert!(
                            ratio >= 4.5,
                            "{id:?} {mode:?} {status} contrast {ratio:.2} < 4.5"
                        );
                    }
                }
            }
        }
    }
}
