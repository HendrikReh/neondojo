//! Canvas charts of the player Stats and Insights tabs.
//!
//! Each function returns a fixed-height canvas that paints with the current
//! [`NeonPalette`]; the numbers behind every chart also appear in a table or
//! a caption next to it.

use crate::theme::NeonPalette;
use crate::ui::chart::{paint_axis_label, paint_horizontal_grid, paint_marker_dot};
use gpui_kit::{
    App, Bounds, FontWeight, Hsla, IntoElement, PathBuilder, Pixels, Point, Styled, TextAlign,
    Window, canvas, fill, point, px, size,
};

const LABEL_SIZE: f32 = 11.0;

/// One polygon of a radar chart.
#[derive(Debug, Clone)]
pub(super) struct RadarSeries {
    pub values: Vec<Option<f64>>,
    pub color: Hsla,
    pub filled: bool,
}

/// A rounded scale maximum above `peak`.
pub(super) fn nice_max(peak: f64) -> f64 {
    if !peak.is_finite() || peak <= 0.0 {
        return 1.0;
    }
    let magnitude = 10f64.powf(peak.log10().floor());
    for step in [1.0, 2.0, 2.5, 5.0, 10.0] {
        let max = step * magnitude;
        if max >= peak {
            return max;
        }
    }
    10.0 * magnitude
}

fn polygon(points: &[Point<Pixels>], color: Hsla, filled: bool, window: &mut Window) {
    if points.len() < 3 {
        return;
    }
    let mut builder = if filled {
        PathBuilder::fill()
    } else {
        PathBuilder::stroke(px(1.5))
    };
    builder.move_to(points[0]);
    for &pt in &points[1..] {
        builder.line_to(pt);
    }
    builder.close();
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn line(from: Point<Pixels>, to: Point<Pixels>, color: Hsla, width: f32, window: &mut Window) {
    let mut builder = PathBuilder::stroke(px(width));
    builder.move_to(from);
    builder.line_to(to);
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn label(
    window: &mut Window,
    cx: &mut App,
    text: &str,
    anchor: Point<Pixels>,
    color: Hsla,
    align: TextAlign,
) {
    paint_axis_label(
        window,
        cx,
        text,
        anchor,
        px(LABEL_SIZE),
        FontWeight::NORMAL,
        color,
        align,
    );
}

/// A radar over `labels` with one polygon per series, scaled to `max` at
/// the rim. `ring_labels` names the value of each of the four rings.
pub(super) fn radar(
    labels: Vec<String>,
    series: Vec<RadarSeries>,
    max: f64,
    ring_labels: [String; 4],
    p: NeonPalette,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let count = labels.len();
            if count < 3 {
                return;
            }
            let center = point(
                bounds.origin.x + bounds.size.width / 2.0,
                bounds.origin.y + bounds.size.height / 2.0,
            );
            // The top axis label sits above the value of the outer ring.
            let radius = (f32::from(bounds.size.height) / 2.0 - 36.0)
                .min(f32::from(bounds.size.width) / 2.0 - 90.0)
                .max(20.0);
            let at = |index: usize, fraction: f32| {
                let angle = -std::f32::consts::FRAC_PI_2
                    + index as f32 * std::f32::consts::TAU / count as f32;
                point(
                    center.x + px(angle.cos() * radius * fraction),
                    center.y + px(angle.sin() * radius * fraction),
                )
            };
            for ring in 1..=4 {
                let fraction = ring as f32 / 4.0;
                let ring_points: Vec<_> = (0..count).map(|i| at(i, fraction)).collect();
                polygon(&ring_points, p.border, false, window);
                label(
                    window,
                    cx,
                    &ring_labels[ring - 1],
                    at(0, fraction) + point(px(4.0), px(-14.0)),
                    p.muted,
                    TextAlign::Left,
                );
            }
            for index in 0..count {
                line(center, at(index, 1.0), p.border, 1.0, window);
            }
            for entry in &series {
                let shape: Vec<_> = entry
                    .values
                    .iter()
                    .enumerate()
                    .map(|(index, value)| {
                        let fraction = value.map_or(0.0, |v| (v / max).clamp(0.0, 1.0)) as f32;
                        at(index, fraction)
                    })
                    .collect();
                if entry.filled {
                    polygon(&shape, entry.color.opacity(0.18), true, window);
                }
                polygon(&shape, entry.color, false, window);
                for (pt, value) in shape.iter().zip(&entry.values) {
                    if value.is_some() {
                        paint_marker_dot(window, *pt, px(2.5), entry.color, None);
                    }
                }
            }
            for (index, text) in labels.iter().enumerate() {
                let anchor = at(index, 1.0);
                let dx = f32::from(anchor.x - center.x);
                let dy = f32::from(anchor.y - center.y);
                let align = if dx.abs() < 4.0 {
                    TextAlign::Center
                } else if dx > 0.0 {
                    TextAlign::Left
                } else {
                    TextAlign::Right
                };
                let offset = point(
                    px(dx.signum() * if dx.abs() < 4.0 { 0.0 } else { 8.0 }),
                    px(if dy < -4.0 && dx.abs() < 4.0 {
                        -32.0
                    } else if dy < -4.0 {
                        -20.0
                    } else if dy > 4.0 {
                        6.0
                    } else {
                        -7.0
                    }),
                );
                label(window, cx, text, anchor + offset, p.text, align);
            }
        },
    )
    .w_full()
    .h(px(280.0))
}

/// Bars around a zero line, one per value, oldest first: positive values in
/// the success colour, negative ones in the error colour, and the average
/// as a line.
pub(super) fn signed_bars(
    values: Vec<f64>,
    average: Option<f64>,
    scale_labels: [String; 2],
    p: NeonPalette,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            if values.is_empty() {
                return;
            }
            let pad_left = 48.0;
            let plot = Bounds {
                origin: bounds.origin + point(px(pad_left), px(8.0)),
                size: size(
                    bounds.size.width - px(pad_left + 8.0),
                    bounds.size.height - px(16.0),
                ),
            };
            let peak = values
                .iter()
                .fold(0.0_f64, |peak, value| peak.max(value.abs()))
                .max(average.map_or(0.0, f64::abs));
            let max = nice_max(peak);
            let mid = f32::from(plot.size.height) / 2.0;
            let y_of = |value: f64| mid - (value / max) as f32 * mid;
            paint_horizontal_grid(
                &plot,
                [px(0.0), px(mid), plot.size.height],
                p.border,
                window,
            );
            label(
                window,
                cx,
                &scale_labels[0],
                plot.origin + point(px(-6.0), px(-6.0)),
                p.muted,
                TextAlign::Right,
            );
            label(
                window,
                cx,
                "0",
                plot.origin + point(px(-6.0), px(mid - 7.0)),
                p.muted,
                TextAlign::Right,
            );
            label(
                window,
                cx,
                &scale_labels[1],
                plot.origin + point(px(-6.0), plot.size.height - px(8.0)),
                p.muted,
                TextAlign::Right,
            );
            let slot = f32::from(plot.size.width) / values.len() as f32;
            let width = (slot * 0.7).clamp(1.0, 14.0);
            for (index, value) in values.iter().enumerate() {
                let x = slot * index as f32 + (slot - width) / 2.0;
                let (top, bottom) = if *value >= 0.0 {
                    (y_of(*value), mid)
                } else {
                    (mid, y_of(*value))
                };
                let color = if *value >= 0.0 {
                    p.success_text
                } else {
                    p.bad_text
                };
                window.paint_quad(fill(
                    Bounds {
                        origin: plot.origin + point(px(x), px(top)),
                        size: size(px(width), px((bottom - top).max(1.0))),
                    },
                    color,
                ));
            }
            if let Some(average) = average {
                let y = plot.origin.y + px(y_of(average));
                line(
                    point(plot.origin.x, y),
                    point(plot.origin.x + plot.size.width, y),
                    p.accent,
                    1.5,
                    window,
                );
            }
        },
    )
    .w_full()
    .h(px(150.0))
}

/// Share of each of the 21 rolls for the player and the opponents, with
/// the expected share as a tick across each group.
pub(super) fn roll_shares(
    labels: Vec<String>,
    own: Vec<f64>,
    opponent: Vec<f64>,
    expected: Vec<f64>,
    p: NeonPalette,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let count = labels.len();
            if count == 0 {
                return;
            }
            let pad_left = 40.0;
            let pad_bottom = 20.0;
            let plot = Bounds {
                origin: bounds.origin + point(px(pad_left), px(8.0)),
                size: size(
                    bounds.size.width - px(pad_left + 8.0),
                    bounds.size.height - px(8.0 + pad_bottom),
                ),
            };
            let peak = own
                .iter()
                .chain(&opponent)
                .chain(&expected)
                .fold(0.0_f64, |peak, value| peak.max(*value));
            let max = nice_max(peak);
            let height = f32::from(plot.size.height);
            let y_of = |value: f64| height - (value / max) as f32 * height;
            paint_horizontal_grid(
                &plot,
                [px(0.0), px(height / 2.0), plot.size.height],
                p.border,
                window,
            );
            for (fraction, y) in [(1.0, 0.0), (0.5, height / 2.0)] {
                label(
                    window,
                    cx,
                    &format!("{:.0}%", max * fraction * 100.0),
                    plot.origin + point(px(-6.0), px(y - 7.0)),
                    p.muted,
                    TextAlign::Right,
                );
            }
            let slot = f32::from(plot.size.width) / count as f32;
            let width = ((slot - 4.0) / 2.0).clamp(1.0, 10.0);
            for (index, text) in labels.iter().enumerate() {
                let left = slot * index as f32 + (slot - 2.0 * width) / 2.0;
                for (offset, values, color) in [(0.0, &own, p.accent), (width, &opponent, p.muted)]
                {
                    let value = values.get(index).copied().unwrap_or(0.0);
                    let top = y_of(value);
                    window.paint_quad(fill(
                        Bounds {
                            origin: plot.origin + point(px(left + offset), px(top)),
                            size: size(px(width), px((height - top).max(0.5))),
                        },
                        color,
                    ));
                }
                if let Some(value) = expected.get(index) {
                    let y = plot.origin.y + px(y_of(*value));
                    line(
                        point(plot.origin.x + px(left - 2.0), y),
                        point(plot.origin.x + px(left + 2.0 * width + 2.0), y),
                        p.warning_text,
                        2.0,
                        window,
                    );
                }
                label(
                    window,
                    cx,
                    text,
                    point(
                        plot.origin.x + px(slot * index as f32 + slot / 2.0),
                        plot.origin.y + plot.size.height + px(4.0),
                    ),
                    p.muted,
                    TextAlign::Center,
                );
            }
        },
    )
    .w_full()
    .h(px(170.0))
}

/// One point of the cube quadrant.
#[derive(Debug, Clone)]
pub(super) struct QuadrantPoint {
    /// Wrong doubles minus missed doubles: positive doubles too early.
    pub doubling: f64,
    /// Wrong takes minus wrong passes: positive takes too much.
    pub taking: f64,
    pub color: Hsla,
    pub label: String,
}

/// The cube tendency: doubling along x, taking along y, centred on zero.
/// `axis_labels` name the ends of the axes: left, right, top and bottom.
pub(super) fn cube_quadrant(
    points: Vec<QuadrantPoint>,
    axis_labels: [String; 4],
    p: NeonPalette,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let pad = 22.0;
            let plot = Bounds {
                origin: bounds.origin + point(px(pad), px(pad)),
                size: size(
                    bounds.size.width - px(2.0 * pad),
                    bounds.size.height - px(2.0 * pad),
                ),
            };
            let peak = points.iter().fold(0.05_f64, |peak, pt| {
                peak.max(pt.doubling.abs()).max(pt.taking.abs())
            });
            let max = nice_max(peak * 1.15);
            let (w, h) = (f32::from(plot.size.width), f32::from(plot.size.height));
            let at = |x: f64, y: f64| {
                point(
                    plot.origin.x + px(w / 2.0 + (x / max) as f32 * w / 2.0),
                    plot.origin.y + px(h / 2.0 - (y / max) as f32 * h / 2.0),
                )
            };
            window.paint_quad(fill(plot, p.surface_alt));
            line(at(-max, 0.0), at(max, 0.0), p.border_strong, 1.0, window);
            line(at(0.0, -max), at(0.0, max), p.border_strong, 1.0, window);
            let [left, right, top, bottom] = &axis_labels;
            label(
                window,
                cx,
                left,
                point(plot.origin.x, plot.origin.y + plot.size.height + px(4.0)),
                p.muted,
                TextAlign::Left,
            );
            label(
                window,
                cx,
                right,
                point(
                    plot.origin.x + plot.size.width,
                    plot.origin.y + plot.size.height + px(4.0),
                ),
                p.muted,
                TextAlign::Right,
            );
            label(
                window,
                cx,
                top,
                point(plot.origin.x + px(w / 2.0), plot.origin.y - px(18.0)),
                p.muted,
                TextAlign::Center,
            );
            label(
                window,
                cx,
                bottom,
                point(
                    plot.origin.x + px(w / 2.0),
                    plot.origin.y + plot.size.height + px(4.0),
                ),
                p.muted,
                TextAlign::Center,
            );
            // Each name goes right, left, above or below its dot: the first
            // spot inside the chart that covers no dot and no earlier name.
            let centers: Vec<_> = points.iter().map(|pt| at(pt.doubling, pt.taking)).collect();
            let mut taken: Vec<Bounds<Pixels>> = centers
                .iter()
                .map(|center| Bounds {
                    origin: *center - point(px(6.0), px(6.0)),
                    size: size(px(12.0), px(12.0)),
                })
                .collect();
            for (pt, center) in points.iter().zip(&centers) {
                paint_marker_dot(
                    window,
                    *center,
                    px(5.0),
                    pt.color,
                    Some((p.surface, px(1.5))),
                );
            }
            for (index, (pt, &center)) in points.iter().zip(&centers).enumerate() {
                let width = px(pt.label.chars().count() as f32 * LABEL_SIZE * 0.6);
                let spots = [
                    (point(px(9.0), px(-7.0)), TextAlign::Left),
                    (point(px(-9.0), px(-7.0)), TextAlign::Right),
                    (point(px(0.0), px(-22.0)), TextAlign::Center),
                    (point(px(0.0), px(8.0)), TextAlign::Center),
                ];
                let area = |(offset, align): (Point<Pixels>, TextAlign)| {
                    let anchor = center + offset;
                    let left = match align {
                        TextAlign::Left => anchor.x,
                        TextAlign::Right => anchor.x - width,
                        TextAlign::Center => anchor.x - width / 2.0,
                    };
                    Bounds {
                        origin: point(left, anchor.y),
                        size: size(width, px(LABEL_SIZE * 1.25)),
                    }
                };
                let free = |spot| {
                    let area = area(spot);
                    area.left() >= bounds.left()
                        && area.right() <= bounds.right()
                        && area.top() >= bounds.top()
                        && area.bottom() <= bounds.bottom()
                        && !taken
                            .iter()
                            .enumerate()
                            .any(|(other, rect)| other != index && rect.intersects(&area))
                };
                let (offset, align) = spots
                    .into_iter()
                    .find(|&spot| free(spot))
                    .unwrap_or(spots[0]);
                taken.push(area((offset, align)));
                label(window, cx, &pt.label, center + offset, pt.color, align);
            }
        },
    )
    .w(px(320.0))
    .h(px(260.0))
}

#[cfg(test)]
mod tests {
    use super::nice_max;

    #[test]
    fn scales_round_up_to_a_readable_maximum() {
        assert_eq!(nice_max(0.0), 1.0);
        assert_eq!(nice_max(7.3), 10.0);
        assert_eq!(nice_max(11.0), 20.0);
        assert_eq!(nice_max(0.042), 0.05);
        assert_eq!(nice_max(2.2), 2.5);
    }
}
