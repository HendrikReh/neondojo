//! Shared chart rendering helpers backed by `gpui_kit::component::plot`.
//!
//! Centralizes gridlines (`plot::Grid`), linear series strokes (`plot::shape::Line`),
//! circular data markers, and tabular-numeral axis labels for `PlayerRatingTrendView`
//! and `SimilarPracticeChartView`.

use crate::theme::tabular_nums_features;
use gpui_kit::{
    App, BorderStyle, Bounds, Corners, Font, FontWeight, Hsla, Pixels, Point, SharedString,
    TextAlign, TextRun, Window,
    component::plot::{Curve, Grid, shape::Line},
    point, px, quad, size,
};

/// Paints horizontal grid lines across `plot_bounds` at local `y_offsets` (from top of `plot_bounds`)
/// using `gpui_kit::component::plot::Grid`.
pub fn paint_horizontal_grid(
    plot_bounds: &Bounds<Pixels>,
    y_offsets: impl IntoIterator<Item = Pixels>,
    color: Hsla,
    window: &mut Window,
) {
    Grid::new()
        .y(y_offsets)
        .stroke(color)
        .paint(plot_bounds, window);
}

/// Paints a linear polyline series over `plot_bounds` from local `(x, y)` coordinates
/// using `gpui_kit::component::plot::shape::Line`.
pub fn paint_line_series(
    plot_bounds: &Bounds<Pixels>,
    local_points: Vec<(f32, f32)>,
    color: Hsla,
    stroke_width: Pixels,
    window: &mut Window,
) {
    if local_points.len() < 2 {
        return;
    }
    Line::new()
        .data(local_points)
        .x(|pt| Some(pt.0))
        .y(|pt| Some(pt.1))
        .curve(Curve::Linear)
        .stroke(color)
        .stroke_width(stroke_width)
        .paint(plot_bounds, window);
}

/// Paints a circular scatter/highlight marker centered at `center`.
pub fn paint_marker_dot(
    window: &mut Window,
    center: Point<Pixels>,
    radius: Pixels,
    fill_color: Hsla,
    stroke: Option<(Hsla, Pixels)>,
) {
    let d = radius * 2.0;
    let bounds = Bounds {
        origin: point(center.x - radius, center.y - radius),
        size: size(d, d),
    };
    let (border_color, border_width) = stroke.unwrap_or((Hsla::transparent_black(), px(0.0)));
    window.paint_quad(quad(
        bounds,
        Corners::all(radius),
        fill_color,
        border_width,
        border_color,
        BorderStyle::Solid,
    ));
}

/// Paints a tabular-numeral chart axis label at `anchor` aligned by `align`.
#[allow(clippy::too_many_arguments)]
pub fn paint_axis_label(
    window: &mut Window,
    cx: &mut App,
    text: &str,
    anchor: Point<Pixels>,
    font_size: Pixels,
    weight: FontWeight,
    color: Hsla,
    align: TextAlign,
) {
    if text.is_empty() {
        return;
    }
    let shared: SharedString = text.to_string().into();
    let font = Font {
        weight,
        features: tabular_nums_features(),
        ..Default::default()
    };
    let run = TextRun {
        len: shared.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(shared, font_size, &[run], None);
    let line_h = font_size * 1.25;
    let x = match align {
        TextAlign::Left => anchor.x,
        TextAlign::Center => anchor.x - shaped.width / 2.0,
        TextAlign::Right => anchor.x - shaped.width,
    };
    let _ = shaped.paint(
        point(x, anchor.y),
        line_h,
        TextAlign::Left,
        None,
        window,
        cx,
    );
}
