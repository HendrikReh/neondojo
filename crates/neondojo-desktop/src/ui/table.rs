//! NeonDojo's dense styling for GPUI Kit's semantic table primitives.
//! Row and column indices are one-based, including the heading row.

use std::{cell::Cell, cmp::Ordering, rc::Rc};

use crate::local_state::{LocalUiState, MAX_COLUMN_WIDTH, TablePreferences, TableSort};
use crate::theme::{NeonPalette, NeonTypographyExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, AppContext, BorrowAppContext, Context, DragMoveEvent, ElementId, Global,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    base::{StyledExt, Table, TableCell, TableHead, TableRow},
    canvas, div, px,
};

/// Apply the same width to a column's heading and each of its cells.
#[derive(Clone, Copy)]
pub enum ColumnWidth {
    Fixed(f32),
    Fill(f32),
}

impl ColumnWidth {
    pub fn apply<T: Styled>(self, element: T) -> T {
        match self {
            Self::Fixed(width) => element
                .w(px(width))
                .min_w_0()
                .flex_shrink_0()
                .overflow_hidden(),
            Self::Fill(min) => element.flex_1().min_w(px(min)),
        }
    }
}

const ROW_INSET: f32 = 8.;

pub fn root(id: impl Into<ElementId>, p: NeonPalette) -> Table {
    Table::new(id)
        .v_flex()
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .shadow(p.card_shadow())
        .overflow_hidden()
}

/// Fit a table to the viewport while leaving space for the columns at their minimums.
pub fn sized(
    id: impl Into<ElementId>,
    p: NeonPalette,
    columns: impl IntoIterator<Item = ColumnWidth>,
    gap: f32,
) -> Table {
    let mut width = 2. * (1. + ROW_INSET);
    for (i, column) in columns.into_iter().enumerate() {
        let (ColumnWidth::Fixed(min) | ColumnWidth::Fill(min)) = column;
        width += min + if i > 0 { gap } else { 0. };
    }
    root(id, p).w(px(width)).min_w_full().flex_shrink_0()
}

pub fn scroll(id: impl Into<ElementId>, table: impl IntoElement) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .w_full()
        .min_w_0()
        .max_w_full()
        .overflow_x_scroll()
        .child(table)
}

pub fn header(id: impl Into<ElementId>, p: NeonPalette) -> TableRow {
    row(id, 1, p)
        .bg(p.surface_alt)
        .text_table_heading()
        .text_color(p.muted)
}

/// Creates one-based data cells with the widths in the column definition.
pub fn cells<'a>(columns: &'a [(ColumnWidth, &'static str)]) -> impl Fn(usize) -> TableCell + 'a {
    move |index| columns[index - 1].0.apply(cell(index))
}

pub fn row(id: impl Into<ElementId>, index: usize, p: NeonPalette) -> TableRow {
    TableRow::new(id, index)
        .h_flex()
        .w_full()
        .items_center()
        .gap(px(6.))
        .px(px(ROW_INSET))
        .py(px(5.))
        .border_b_1()
        .border_color(p.border)
        .text_table()
}

/// Makes a clickable row a tab stop: Tab reaches it, Enter or Space runs its
/// click handler, and keyboard focus draws an accent border around it.
pub fn activatable(row: TableRow, p: NeonPalette) -> TableRow {
    row.tab_index(0)
        .focus_visible(move |style| style.border_1().border_color(p.accent))
}

pub fn head(index: usize) -> TableHead {
    TableHead::new(("heading", index), index)
}

pub fn cell(index: usize) -> TableCell {
    TableCell::new(("cell", index), index)
}

/// Render compact summary rows with sortable data and arbitrary cell content.
pub fn summary<const N: usize, E: IntoElement>(
    layout: Layout,
    label: impl Into<SharedString>,
    palette: NeonPalette,
    columns: [(ColumnWidth, &'static str); N],
    rows: impl IntoIterator<Item = ([SortKey; N], [E; N])>,
) -> impl IntoElement {
    let columns = layout.columns(columns);
    let cells = cells(&columns);
    let rows = layout.sorted(rows, |(keys, _), col| {
        keys.get(col).cloned().unwrap_or(SortKey::Missing)
    });
    let grid = sized(layout.id, palette, columns.map(|(width, _)| width), 6.)
        .accessibility_label(label)
        .row_count(rows.len() + 1)
        .column_count(N)
        .child(layout.text_header("headings", palette, &columns))
        .children(
            rows.into_iter()
                .enumerate()
                .map(|(index, (_, cells_content))| {
                    row(("summary-row", index), index + 2, palette)
                        .text_color(palette.text)
                        .children(
                            cells_content
                                .into_iter()
                                .enumerate()
                                .map(|(col, content)| cells(col + 1).child(content)),
                        )
                }),
        );
    scroll("summary-scroll", grid)
}

/// The identity belongs to the table, independent of its current query or locale.
pub struct Layout {
    id: &'static str,
    prefs: TablePreferences,
}

impl Layout {
    pub fn new(id: &'static str, cx: &App) -> Self {
        let prefs = cx
            .try_global::<LocalUiState>()
            .and_then(|state| state.tables.get(id))
            .cloned()
            .unwrap_or_default();
        Self { id, prefs }
    }

    pub fn width(&self, index: usize, default: ColumnWidth) -> ColumnWidth {
        self.prefs
            .widths
            .get(&index.to_string())
            .map_or(default, |width| ColumnWidth::Fixed(*width as f32))
    }

    pub fn widths<const N: usize>(&self, widths: [ColumnWidth; N]) -> [ColumnWidth; N] {
        std::array::from_fn(|index| self.width(index, widths[index]))
    }

    pub fn columns<const N: usize>(
        &self,
        columns: [(ColumnWidth, &'static str); N],
    ) -> [(ColumnWidth, &'static str); N] {
        std::array::from_fn(|index| (self.width(index, columns[index].0), columns[index].1))
    }

    pub fn sort(&self) -> Option<(usize, bool)> {
        let sort = self.prefs.sort.as_ref()?;
        Some((sort.column.parse().ok()?, sort.descending))
    }

    pub fn sorted<T>(
        &self,
        rows: impl IntoIterator<Item = T>,
        key: impl Fn(&T, usize) -> SortKey,
    ) -> Vec<T> {
        let mut rows: Vec<_> = rows.into_iter().collect();
        if let Some((column, descending)) = self.sort() {
            rows.sort_by_cached_key(|row| DirectedKey(key(row, column), descending));
        }
        rows
    }

    pub fn head(&self, index: usize, p: NeonPalette) -> TableHead {
        self.resize_head(head(index + 1), index, p)
    }

    pub fn resize_head(&self, head: TableHead, index: usize, p: NeonPalette) -> TableHead {
        let id = self.id;
        let measured = Rc::new(Cell::new(px(0.)));
        let column = ColumnDrag { id, index };
        let measure = measured.clone();
        head.relative()
            .child(
                canvas(
                    move |bounds, _, _| measure.set(bounds.size.width),
                    |_, (), _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .id(("resize-column", index))
                    .test_support()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(px(6.))
                    .occlude()
                    .cursor_col_resize()
                    .hover(move |style| style.bg(p.accent.opacity(0.35)))
                    .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                        cx.stop_propagation();
                        cx.set_global(ResizeStart {
                            column,
                            x: event.position.x,
                            width: measured.get(),
                        });
                    })
                    .on_drag(column, |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.new(|_| ColumnDragPreview)
                    })
                    .on_drag_move(move |event: &DragMoveEvent<ColumnDrag>, window, cx| {
                        if *event.drag(cx) != column {
                            return;
                        }
                        let Some(origin) = cx
                            .try_global::<ResizeStart>()
                            .filter(|origin| origin.column == column)
                        else {
                            return;
                        };
                        let width =
                            f32::from(origin.width + event.event.position.x - origin.x).round();
                        let width = (width as u32).clamp(24, MAX_COLUMN_WIDTH);
                        let column = index.to_string();
                        if cx
                            .try_global::<LocalUiState>()
                            .and_then(|state| state.tables.get(id))
                            .and_then(|prefs| prefs.widths.get(&column))
                            == Some(&width)
                        {
                            return;
                        }
                        update_preferences(id, cx, |prefs| {
                            prefs.widths.insert(column, width);
                        });
                        window.refresh();
                    }),
            )
    }

    pub fn heading(&self, index: usize, label: &'static str, p: NeonPalette) -> TableHead {
        self.heading_with(head(index + 1), index, label, p, |_, _| {})
    }

    /// A heading that ends where right-aligned values, such as numbers, end.
    pub fn heading_end(&self, index: usize, label: &'static str, p: NeonPalette) -> TableHead {
        self.aligned_heading(head(index + 1), index, label, p, Align::End, |_, _| {})
    }

    pub fn heading_with(
        &self,
        head: TableHead,
        index: usize,
        label: &'static str,
        p: NeonPalette,
        on_sort: impl Fn(&mut Window, &mut App) + 'static,
    ) -> TableHead {
        self.aligned_heading(head, index, label, p, Align::Start, on_sort)
    }

    fn aligned_heading(
        &self,
        head: TableHead,
        index: usize,
        label: &'static str,
        p: NeonPalette,
        align: Align,
        on_sort: impl Fn(&mut Window, &mut App) + 'static,
    ) -> TableHead {
        let sort = self
            .sort()
            .filter(|(column, _)| *column == index)
            .map(|(_, desc)| desc);
        let id = self.id;
        let button = aligned_sort_button(index, label, sort, p, align, move |window, cx| {
            update_preferences(id, cx, |prefs| {
                prefs.sort = Some(TableSort::new(index.to_string(), sort == Some(false)));
            });
            on_sort(window, cx);
            window.refresh();
        });
        self.resize_head(head.child(button), index, p)
    }

    /// A plain heading that ends where right-aligned cells, such as row actions, end.
    pub fn head_end(&self, index: usize, label: &'static str, p: NeonPalette) -> TableHead {
        self.head(index, p).h_flex().justify_end().child(label)
    }

    pub fn text_header(
        &self,
        id: impl Into<ElementId>,
        p: NeonPalette,
        columns: &[(ColumnWidth, &'static str)],
    ) -> TableRow {
        self.aligned_text_header(id, p, columns, |_| false)
    }

    /// Sortable headings where `end(index)` marks the zero-based columns whose
    /// values are right-aligned.
    pub fn aligned_text_header(
        &self,
        id: impl Into<ElementId>,
        p: NeonPalette,
        columns: &[(ColumnWidth, &'static str)],
        end: impl Fn(usize) -> bool,
    ) -> TableRow {
        header(id, p).children(columns.iter().enumerate().map(|(index, (width, label))| {
            width.apply(if end(index) {
                self.heading_end(index, label, p)
            } else {
                self.heading(index, label, p)
            })
        }))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ColumnDrag {
    id: &'static str,
    index: usize,
}

// GPUI can repaint the header between mouse-down and drag activation.
struct ResizeStart {
    column: ColumnDrag,
    x: Pixels,
    width: Pixels,
}

impl Global for ResizeStart {}

struct ColumnDragPreview;

impl Render for ColumnDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Align {
    Start,
    End,
}

pub fn sort_button(
    index: usize,
    label: &'static str,
    descending: Option<bool>,
    p: NeonPalette,
    on_sort: impl Fn(&mut Window, &mut App) + 'static,
) -> gpui_kit::base::Button {
    aligned_sort_button(index, label, descending, p, Align::Start, on_sort)
}

fn aligned_sort_button(
    index: usize,
    label: &'static str,
    descending: Option<bool>,
    p: NeonPalette,
    align: Align,
    on_sort: impl Fn(&mut Window, &mut App) + 'static,
) -> gpui_kit::base::Button {
    gpui_kit::base::Button::new(("sort-column", index))
        .accessibility_label(label)
        .focus_visible(move |style| style.border_1().border_color(p.accent))
        .w_full()
        .cursor_pointer()
        // Start-aligned labels keep clear of the resize handle; end-aligned
        // labels share the cell's right edge with the values below them.
        .map(|button| match align {
            Align::Start => button.justify_start().pr(px(6.)),
            Align::End => button.justify_end(),
        })
        .child(div().min_w_0().truncate().child(label))
        .when_some(descending, |button, descending| {
            button
                .text_color(p.accent)
                .child(if descending { "↓" } else { "↑" })
        })
        .on_click(move |_, window, cx| on_sort(window, cx))
}

pub fn update_preferences(
    id: &'static str,
    cx: &mut App,
    update: impl FnOnce(&mut TablePreferences),
) {
    if cx.has_global::<LocalUiState>() {
        cx.update_global::<LocalUiState, _>(|state, _| {
            update(state.tables.entry(id.to_owned()).or_default());
            #[cfg(not(test))]
            state.save_debounced(LocalUiState::default_path());
        });
    }
}

/// The underlying value of a cell, before display formatting or localization.
#[derive(Clone, PartialEq, PartialOrd)]
pub enum SortKey {
    Number(f64),
    Pair(i32, i32),
    Equity(String, f64),
    Text(String),
    Missing,
}

impl SortKey {
    pub fn text(value: impl AsRef<str>) -> Self {
        Self::Text(value.as_ref().to_lowercase())
    }

    pub fn number(value: impl Into<f64>) -> Self {
        let value = value.into();
        if value.is_finite() {
            Self::Number(value)
        } else {
            Self::Missing
        }
    }

    pub fn equity(unit: &str, value: Option<f64>) -> Self {
        value
            .filter(|value| value.is_finite())
            .map_or(Self::Missing, |value| Self::Equity(unit.to_owned(), value))
    }

    pub fn optional(value: Option<impl Into<f64>>) -> Self {
        value.map_or(Self::Missing, Self::number)
    }
}

struct DirectedKey(SortKey, bool);

impl Ord for DirectedKey {
    fn cmp(&self, other: &Self) -> Ordering {
        use SortKey::Missing;
        match (&self.0, &other.0) {
            (Missing, Missing) => Ordering::Equal,
            (Missing, _) => Ordering::Greater,
            (_, Missing) => Ordering::Less,
            (left, right) => {
                let order = left.partial_cmp(right).unwrap_or(Ordering::Equal);
                if self.1 { order.reverse() } else { order }
            }
        }
    }
}

impl PartialOrd for DirectedKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for DirectedKey {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for DirectedKey {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{NeonPaletteId, ResolvedMode};
    use gpui_kit::{TestAppContext, point, test::TestWindowExt};

    struct Results;

    impl Render for Results {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = NeonPalette::resolve(NeonPaletteId::Graphite, ResolvedMode::Light);
            let layout = Layout::new("resize-sort-test", cx);
            let columns = layout.columns([
                (ColumnWidth::Fill(100.), "Move"),
                (ColumnWidth::Fixed(80.), "Loss"),
            ]);
            let rows = layout.sorted(
                [("large", Some(10)), ("missing", None), ("small", Some(2))],
                |row, col| {
                    if col == 0 {
                        SortKey::text(row.0)
                    } else {
                        SortKey::optional(row.1)
                    }
                },
            );
            let cell = cells(&columns);
            scroll(
                "results-scroll",
                sized("results", palette, columns.map(|c| c.0), 6.)
                    .child(layout.text_header("headings", palette, &columns))
                    .children(rows.into_iter().enumerate().map(|(index, (id, value))| {
                        row(id, index + 2, palette).child(cell(1).child(id)).child(
                            cell(2).child(
                                value.map_or_else(|| "—".to_owned(), |value| value.to_string()),
                            ),
                        )
                    })),
            )
        }
    }

    #[gpui_kit::test]
    fn resizing_and_sorting_survive_reopening_the_table(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_global(LocalUiState::default()));
        let window = cx.add_window(|_, _| Results);
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("ui-state.json");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let from = window.find(("resize-column", 1usize)).bounds().center();
            window.drag(from, point(from.x + px(42.), from.y), cx);
            window.render_frame(cx);
            assert_eq!(
                window.find(("heading", 2usize)).bounds().size.width,
                px(122.)
            );
            window.click(("sort-column", 1usize), cx);
            assert!(window.find("small").bounds().top() < window.find("large").bounds().top());
            window.click(("sort-column", 1usize), cx);
            assert!(window.find("large").bounds().top() < window.find("small").bounds().top());
            assert!(window.find("small").bounds().top() < window.find("missing").bounds().top());
            cx.global::<LocalUiState>().save_atomic(&settings).unwrap();
        })
        .unwrap();
        cx.update(|cx| cx.set_global(LocalUiState::load_or_default(&settings)));
        let reopened = cx.add_window(|_, _| Results);
        cx.update_window(reopened.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find(("heading", 2usize)).bounds().size.width,
                px(122.)
            );
            assert!(window.find("large").bounds().top() < window.find("small").bounds().top());
            assert!(window.find("small").bounds().top() < window.find("missing").bounds().top());
        })
        .unwrap();
    }

    struct ClickRows {
        plain: Rc<Cell<usize>>,
        activatable: Rc<Cell<usize>>,
    }

    impl Render for ClickRows {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let palette = NeonPalette::resolve(NeonPaletteId::Graphite, ResolvedMode::Light);
            let plain = Rc::clone(&self.plain);
            let activatable_clicks = Rc::clone(&self.activatable);
            Table::new("click-rows")
                .child(
                    row("plain-row", 2, palette)
                        .on_click(move |_, _, _| plain.set(plain.get() + 1))
                        .child(cell(1).child("Plain")),
                )
                .child(
                    activatable(row("activatable-row", 3, palette), palette)
                        .on_click(move |_, _, _| {
                            activatable_clicks.set(activatable_clicks.get() + 1)
                        })
                        .child(cell(1).child("Open")),
                )
        }
    }

    #[gpui_kit::test]
    fn tab_reaches_activatable_rows_and_enter_or_space_opens_them(cx: &mut TestAppContext) {
        let plain = Rc::new(Cell::new(0));
        let activatable_clicks = Rc::new(Cell::new(0));
        let window = cx.add_window({
            let plain = Rc::clone(&plain);
            let activatable = Rc::clone(&activatable_clicks);
            move |_, _| ClickRows { plain, activatable }
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            // The plain row is no tab stop, so Tab lands on the activatable one.
            window.focus_next(cx);
            window.render_frame(cx);
            window.press("enter", cx);
            window.press("space", cx);
            window.render_frame(cx);
        })
        .unwrap();
        assert_eq!(activatable_clicks.get(), 2);
        assert_eq!(plain.get(), 0);
    }
}
