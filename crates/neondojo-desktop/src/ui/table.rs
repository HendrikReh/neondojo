//! NeonDojo's dense styling for GPUI Kit's semantic table primitives.
//! Row and column indices are one-based, including the heading row.

use crate::theme::{NeonPalette, NeonTypographyExt};
use gpui_kit::{
    ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    base::{StyledExt, Table, TableCell, TableHead, TableRow},
    component::{Sizable, table as kit},
    div, px,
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
            Self::Fixed(width) => element.w(px(width)).flex_shrink_0(),
            Self::Fill(min) => element.flex_1().min_w(px(min)),
        }
    }
}

pub fn root(id: impl Into<ElementId>, p: NeonPalette) -> Table {
    Table::new(id)
        .v_flex()
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .overflow_hidden()
}

/// Fit a table to the viewport while leaving space for the columns at their minimums.
pub fn sized(
    id: impl Into<ElementId>,
    p: NeonPalette,
    columns: impl IntoIterator<Item = ColumnWidth>,
    gap: f32,
) -> Table {
    let mut width = 18.; // Two 1px borders and the 8px row inset on each side.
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

/// Builds a heading row from the same column widths used by its data cells.
pub fn text_header(
    id: impl Into<ElementId>,
    p: NeonPalette,
    columns: &[(ColumnWidth, &'static str)],
) -> TableRow {
    header(id, p).children(
        columns
            .iter()
            .enumerate()
            .map(|(index, (width, label))| width.apply(head(index + 1)).child(*label)),
    )
}

/// Creates one-based data cells with the widths in the column definition.
pub fn cells<'a>(columns: &'a [(ColumnWidth, &'static str)]) -> impl Fn(usize) -> TableCell + 'a {
    move |index| columns[index - 1].0.apply(cell(index))
}

pub fn row(id: impl Into<ElementId>, index: usize, p: NeonPalette) -> TableRow {
    TableRow::new(id, index)
        .h_flex()
        .items_center()
        .gap(px(6.))
        .px(px(8.))
        .py(px(5.))
        .border_b_1()
        .border_color(p.border)
        .text_table()
}

pub fn head(index: usize) -> TableHead {
    TableHead::new(("heading", index), index)
}

pub fn cell(index: usize) -> TableCell {
    TableCell::new(("cell", index), index)
}

/// A dense, stateless GPUI Kit Table for read-only columns with arbitrary cell content.
pub fn summary<const N: usize, E: IntoElement>(
    label: impl Into<SharedString>,
    palette: NeonPalette,
    columns: [(&str, ColumnWidth); N],
    rows: impl IntoIterator<Item = [E; N]>,
) -> kit::Table {
    let header = kit::TableRow::new().children(columns.iter().map(|(label, width)| {
        width
            .apply(kit::TableHead::new().min_w_0())
            .text_table_heading()
            .child(SharedString::from((*label).to_owned()))
    }));
    let body = rows.into_iter().map(|row| {
        kit::TableRow::new().children(columns.iter().zip(row).map(|((_, width), value)| {
            width
                .apply(kit::TableCell::new().min_w_0())
                .text_table()
                .child(value)
        }))
    });
    kit::Table::new()
        .small()
        .accessibility_label(label)
        .bg(palette.surface)
        .text_color(palette.text)
        .child(
            kit::TableHeader::new()
                .bg(palette.surface_alt)
                .text_color(palette.muted)
                .child(header),
        )
        .child(kit::TableBody::new().children(body))
}
