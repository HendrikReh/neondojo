//! NeonDojo's dense styling for GPUI Kit's semantic table primitives.
//! Row and column indices are one-based, including the heading row.

use crate::theme::{NeonPalette, NeonTypographyExt};
use gpui_kit::{
    ElementId, Styled,
    base::{StyledExt, Table, TableCell, TableHead, TableRow},
    px,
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

pub fn header(id: impl Into<ElementId>, p: NeonPalette) -> TableRow {
    row(id, 1, p)
        .bg(p.surface_alt)
        .text_table_heading()
        .text_color(p.muted)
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
