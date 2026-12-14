//! Interactive, collision-free GPUI canvas charts for the player Stats and Insights tabs.
//!
//! Covers:
//! - [`radar`]: outlier-capped or linear multi-series spider chart with rotated ring labels,
//!   dynamic label-measured radius, hover tooltip, and click-to-focus spoke selection.
//! - [`cube_quadrant`]: doubling-vs-taking bias chart with midline side labels, `±max/2` &
//!   `±max` gridlines/ticks, centered target ring, 1D partial-point support, and hover tooltip.
//! - [`signed_bars`]: signed per-match/game/100-roll bars (lollipop stems for `n <= 5`),
//!   cumulative line/area mode, inline mean pill, hover tooltip, and click-to-open-match.
//! - [`roll_shares`]: paired 21-roll distribution bars with `0%` tick, adaptive 1-decimal
//!   Y ticks below `10%`, `1.5px` paired-bar gap, narrow-width label thinning, and hover tooltip.

use crate::theme::{NeonPalette, NeonTypographyExt, tabular_nums_features};
use crate::ui::chart::{paint_axis_label, paint_horizontal_grid, paint_marker_dot};
use gpui_kit::{
    App, BorderStyle, Bounds, Corners, Font, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, PathBuilder, Pixels, Point,
    SharedString, StatefulInteractiveElement, Styled, TextAlign, TextRun, Window, base::StyledExt,
    canvas, div, fill, point, px, quad, size,
};
use neondojo_i18n::{Locale, format_decimal, format_equity};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const LABEL_SIZE: f32 = 11.0;

#[derive(Default)]
struct ChartHoverState {
    hovered: Option<usize>,
    bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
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

/// Computes the outer-rim scale maximum for a radar chart.
///
/// When `capped` is `true` and a peak outlier exceeds `2×` the 90th-percentile
/// (or second-highest) value, caps the rim at `nice_max(reference)` so the
/// remaining categories stay readable while clipped outliers are flagged on the rim.
pub(super) fn radar_scale_max(values: &[Option<f64>], capped: bool) -> f64 {
    let mut positive: Vec<f64> = values
        .iter()
        .flatten()
        .copied()
        .filter(|v| v.is_finite() && *v > 0.0)
        .collect();
    if positive.is_empty() {
        return 1.0;
    }
    positive.sort_by(f64::total_cmp);
    let peak = *positive.last().unwrap_or(&1.0);
    if !capped || positive.len() < 3 {
        return nice_max(peak);
    }
    let second = positive[positive.len() - 2];
    let p90_idx = ((positive.len() - 1) as f64 * 0.88).floor() as usize;
    let p90 = positive[p90_idx.min(positive.len() - 2)];
    if p90 > 0.0 && peak > 2.0 * p90 {
        return nice_max(p90);
    }
    if second > 0.0 && peak > 2.0 * second {
        return nice_max(second);
    }
    nice_max(peak)
}

fn measure_text_width(window: &mut Window, text: &str, font_size: f32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let shared: SharedString = text.to_string().into();
    let run = TextRun {
        len: shared.len(),
        font: Font {
            weight: FontWeight::NORMAL,
            features: tabular_nums_features(),
            ..Default::default()
        },
        color: Hsla::transparent_black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(shared, px(font_size), &[run], None);
    f32::from(shaped.width)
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

fn stroked_circle(
    center: Point<Pixels>,
    radius: f32,
    color: Hsla,
    stroke_width: f32,
    window: &mut Window,
) {
    let r = px(radius);
    let d = r * 2.0;
    window.paint_quad(quad(
        Bounds {
            origin: point(center.x - r, center.y - r),
            size: size(d, d),
        },
        Corners::all(r),
        Hsla::transparent_black(),
        px(stroke_width),
        color,
        BorderStyle::Solid,
    ));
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

#[allow(clippy::too_many_arguments)]
fn paint_pill(
    window: &mut Window,
    cx: &mut App,
    text: &str,
    anchor: Point<Pixels>,
    fg: Hsla,
    bg: Hsla,
    border: Hsla,
    align: TextAlign,
) {
    if text.is_empty() {
        return;
    }
    let font_size = 10.5_f32;
    let text_w = measure_text_width(window, text, font_size);
    let pad_x = 5.0_f32;
    let pad_y = 2.0_f32;
    let pill_w = text_w + 2.0 * pad_x;
    let pill_h = font_size * 1.25 + 2.0 * pad_y;
    let left = match align {
        TextAlign::Left => f32::from(anchor.x),
        TextAlign::Center => f32::from(anchor.x) - pill_w / 2.0,
        TextAlign::Right => f32::from(anchor.x) - pill_w,
    };
    let top = f32::from(anchor.y) - pill_h / 2.0;
    window.paint_quad(quad(
        Bounds {
            origin: point(px(left), px(top)),
            size: size(px(pill_w), px(pill_h)),
        },
        Corners::all(px(4.0)),
        bg,
        px(1.0),
        border,
        BorderStyle::Solid,
    ));
    paint_axis_label(
        window,
        cx,
        text,
        point(px(left + pad_x), px(top + pad_y)),
        px(font_size),
        FontWeight::SEMIBOLD,
        fg,
        TextAlign::Left,
    );
}

fn hover_strip(
    id: SharedString,
    text: Option<SharedString>,
    active: bool,
    p: NeonPalette,
) -> impl IntoElement {
    div()
        .id(id)
        .h_flex()
        .items_center()
        .min_h(px(22.0))
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(if active {
            p.accent.opacity(0.65)
        } else {
            Hsla::transparent_black()
        })
        .bg(if active {
            p.surface_alt
        } else {
            Hsla::transparent_black()
        })
        .text_meta()
        .tabular_nums()
        .text_color(if active { p.text } else { p.muted })
        .child(text.unwrap_or_else(|| " ".into()))
}

// ---------------------------------------------------------------------------
// 1. Radar Chart
// ---------------------------------------------------------------------------

/// One polygon series of a radar chart.
#[derive(Debug, Clone)]
pub(super) struct RadarSeries {
    pub name: SharedString,
    pub values: Vec<Option<f64>>,
    pub color: Hsla,
    pub filled: bool,
}

pub(super) type RadarSelectCallback = Rc<dyn Fn(usize, &mut Window, &mut App) + 'static>;
pub(super) type MatchSelectCallback = Rc<dyn Fn(Uuid, &mut Window, &mut App) + 'static>;

/// Configuration for the interactive [`radar`] chart.
pub(super) struct RadarConfig {
    pub id: SharedString,
    pub labels: Vec<String>,
    /// Per-spoke tooltip shown when hovering that spoke. Falls back to series values if empty.
    pub tooltips: Vec<SharedString>,
    pub series: Vec<RadarSeries>,
    /// Cap outer rim at a robust percentile when extreme outliers occur.
    pub capped: bool,
    /// Currently focused spoke index (highlighted on the canvas).
    pub selected_index: Option<usize>,
    pub locale: Locale,
    pub on_select: Option<RadarSelectCallback>,
}

fn resolve_radar_spoke(
    bounds: Bounds<Pixels>,
    position: Point<Pixels>,
    count: usize,
) -> Option<usize> {
    if count < 3 || !bounds.contains(&position) {
        return None;
    }
    let cx = f32::from(bounds.origin.x + bounds.size.width / 2.0);
    let cy = f32::from(bounds.origin.y + bounds.size.height / 2.0);
    let dx = f32::from(position.x) - cx;
    let dy = f32::from(position.y) - cy;
    let dist = dx.hypot(dy);
    let max_dist = f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.55;
    if dist < 4.0 || dist > max_dist {
        return None;
    }
    // Spoke 0 is at -FRAC_PI_2; angles advance clockwise.
    let mut angle = dy.atan2(dx) + std::f32::consts::FRAC_PI_2;
    if angle < 0.0 {
        angle += std::f32::consts::TAU;
    }
    let step = std::f32::consts::TAU / count as f32;
    let idx = ((angle / step).round() as usize) % count;
    Some(idx)
}

/// Interactive spider/radar chart with outlier-capping, rotated ring labels,
/// dynamically measured label margins, hover tooltips, and click-to-focus.
pub(super) fn radar(
    config: RadarConfig,
    p: NeonPalette,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let count = config.labels.len();
    let all_values: Vec<Option<f64>> = config
        .series
        .iter()
        .flat_map(|s| s.values.iter().copied())
        .collect();
    let max = radar_scale_max(&all_values, config.capped);
    let ring_labels = [0.25, 0.5, 0.75, 1.0].map(|f| format_decimal(config.locale, max * f, 0, 1));

    let state = window.use_keyed_state(
        SharedString::from(format!("{}-radar-hover", config.id)),
        cx,
        |_, _| ChartHoverState::default(),
    );
    let hovered = state.read(cx).hovered.filter(|&i| i < count);
    let bounds_slot = Arc::clone(&state.read(cx).bounds);
    let selected = config.selected_index.filter(|&i| i < count);
    let active_spoke = hovered.or(selected);

    let tooltip_text = active_spoke.map(|idx| {
        if let Some(tip) = config.tooltips.get(idx)
            && !tip.is_empty()
        {
            return tip.clone();
        }
        let parts: Vec<String> = config
            .series
            .iter()
            .filter_map(|s| {
                let val = s.values.get(idx).copied().flatten()?;
                Some(format!(
                    "{} {}",
                    s.name,
                    format_decimal(config.locale, val, 1, 1)
                ))
            })
            .collect();
        SharedString::from(format!("{}: {}", config.labels[idx], parts.join(" · ")))
    });

    let paint_labels = config.labels;
    let paint_series = config.series;
    let capped = config.capped;
    let locale = config.locale;
    let bounds_for_paint = Arc::clone(&bounds_slot);

    let chart_canvas = canvas(
        move |bounds, _, _| {
            if let Ok(mut guard) = bounds_for_paint.lock() {
                *guard = Some(bounds);
            }
        },
        move |bounds, (), window, cx| {
            if count < 3 {
                return;
            }
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let center = point(
                bounds.origin.x + bounds.size.width / 2.0,
                bounds.origin.y + bounds.size.height / 2.0,
            );
            // Measure left/right side labels so long localized names never clip.
            let mut max_side_w = 56.0_f32;
            for (index, text) in paint_labels.iter().enumerate() {
                let angle = -std::f32::consts::FRAC_PI_2
                    + index as f32 * std::f32::consts::TAU / count as f32;
                if angle.cos().abs() > 0.15 {
                    let tw = measure_text_width(window, text, LABEL_SIZE);
                    max_side_w = max_side_w.max(tw);
                }
            }
            let radius = (h / 2.0 - 30.0)
                .min(w / 2.0 - (max_side_w + 18.0))
                .max(24.0);
            let spoke_angle = |index: usize| {
                -std::f32::consts::FRAC_PI_2 + index as f32 * std::f32::consts::TAU / count as f32
            };
            let at_angle = |angle: f32, fraction: f32| {
                point(
                    center.x + px(angle.cos() * radius * fraction),
                    center.y + px(angle.sin() * radius * fraction),
                )
            };
            let at = |index: usize, fraction: f32| at_angle(spoke_angle(index), fraction);

            let grid_color = p.border.opacity(0.65);
            let ring_angle = -std::f32::consts::FRAC_PI_2 + 15.0_f32.to_radians();
            for ring in 1..=4 {
                let fraction = ring as f32 / 4.0;
                let ring_points: Vec<_> = (0..count).map(|i| at(i, fraction)).collect();
                polygon(&ring_points, grid_color, false, window);
                // Place ring scale labels +15° off spoke 0 so they never collide with "Opening".
                let anchor = at_angle(ring_angle, fraction);
                label(
                    window,
                    cx,
                    &ring_labels[ring - 1],
                    anchor + point(px(3.0), px(-6.0)),
                    p.muted,
                    TextAlign::Left,
                );
            }
            for index in 0..count {
                let is_active = active_spoke == Some(index);
                let (col, width) = if is_active {
                    (p.accent.opacity(0.6), 1.75)
                } else {
                    (grid_color, 1.0)
                };
                line(center, at(index, 1.0), col, width, window);
            }

            let mut clipped_pills: Vec<(usize, f64, Hsla)> = Vec::new();
            for entry in &paint_series {
                let shape: Vec<_> = entry
                    .values
                    .iter()
                    .enumerate()
                    .map(|(index, value)| {
                        let fraction = value.map_or(0.0, |v| (v / max).clamp(0.0, 1.0)) as f32;
                        at(index, fraction)
                    })
                    .collect();
                if entry.values.iter().all(Option::is_some) {
                    if entry.filled {
                        polygon(&shape, entry.color.opacity(0.18), true, window);
                    }
                    polygon(&shape, entry.color, false, window);
                } else {
                    // A missing observation is a gap, never a zero-loss vertex.
                    for (i, pt) in shape.iter().enumerate() {
                        let j = (i + 1) % shape.len();
                        if entry.values[i].is_some() && entry.values[j].is_some() {
                            line(*pt, shape[j], entry.color, 1.5, window);
                        }
                    }
                }
                for (index, (pt, value)) in shape.iter().zip(&entry.values).enumerate() {
                    let Some(v) = value else {
                        continue;
                    };
                    let is_clipped = capped && *v > max * 1.001;
                    let is_active = active_spoke == Some(index);
                    if is_clipped {
                        paint_marker_dot(window, *pt, px(6.5), entry.color.opacity(0.24), None);
                        paint_marker_dot(
                            window,
                            *pt,
                            px(3.5),
                            entry.color,
                            Some((p.surface, px(1.25))),
                        );
                        clipped_pills.push((index, *v, entry.color));
                    } else if is_active {
                        paint_marker_dot(window, *pt, px(6.0), entry.color.opacity(0.22), None);
                        paint_marker_dot(
                            window,
                            *pt,
                            px(3.5),
                            entry.color,
                            Some((p.surface, px(1.25))),
                        );
                    } else {
                        paint_marker_dot(window, *pt, px(2.5), entry.color, None);
                    }
                }
            }

            // Paint clipped outlier value pills along the rim (deduped per spoke by keeping highest).
            let mut best_clipped: Vec<(usize, f64, Hsla)> = Vec::new();
            for (idx, val, col) in clipped_pills {
                if let Some(existing) = best_clipped.iter_mut().find(|(i, _, _)| *i == idx) {
                    if val > existing.1 {
                        existing.1 = val;
                        existing.2 = col;
                    }
                } else {
                    best_clipped.push((idx, val, col));
                }
            }
            for (idx, val, col) in best_clipped {
                let angle = spoke_angle(idx);
                let rim = at_angle(angle, 0.86);
                let text = format_decimal(locale, val, 1, 1);
                paint_pill(
                    window,
                    cx,
                    &text,
                    rim,
                    col,
                    p.surface,
                    col.opacity(0.55),
                    TextAlign::Center,
                );
            }

            let line_h = LABEL_SIZE * 1.25;
            for (index, text) in paint_labels.iter().enumerate() {
                let angle = spoke_angle(index);
                let anchor = at_angle(angle, 1.0);
                let cos_a = angle.cos();
                let sin_a = angle.sin();
                let align = if cos_a.abs() < 0.12 {
                    TextAlign::Center
                } else if cos_a > 0.0 {
                    TextAlign::Left
                } else {
                    TextAlign::Right
                };
                let x_off = if cos_a.abs() < 0.12 {
                    0.0
                } else {
                    cos_a.signum() * 8.0
                };
                // Smooth symmetric vertical offset removes upper-diagonal skew.
                let y_off = if sin_a < -0.85 {
                    -(line_h + 6.0)
                } else if sin_a > 0.85 {
                    6.0
                } else {
                    -line_h / 2.0 + sin_a * 8.0
                };
                let is_active = active_spoke == Some(index);
                paint_axis_label(
                    window,
                    cx,
                    text,
                    anchor + point(px(x_off), px(y_off)),
                    px(LABEL_SIZE),
                    if is_active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    },
                    if is_active { p.accent } else { p.text },
                    align,
                );
            }
        },
    )
    .size_full();

    let state_hover = state.clone();
    let state_move = state.clone();
    let state_click = state.clone();
    let on_select = config.on_select;
    let clickable = on_select.is_some();

    let mut interactive = div()
        .id(SharedString::from(format!("{}-canvas", config.id)))
        .w_full()
        .h(px(280.0))
        .on_hover(move |&inside, window, cx| {
            if !inside {
                let mut changed = false;
                state_hover.update(cx, |s, _| {
                    if s.hovered.take().is_some() {
                        changed = true;
                    }
                });
                if changed {
                    window.refresh();
                }
            }
        })
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            let next = state_move
                .read(cx)
                .bounds
                .lock()
                .ok()
                .and_then(|g| *g)
                .and_then(|b| resolve_radar_spoke(b, event.position, count));
            let mut changed = false;
            state_move.update(cx, |s, _| {
                if s.hovered != next {
                    s.hovered = next;
                    changed = true;
                }
            });
            if changed {
                window.refresh();
            }
        })
        .child(chart_canvas);

    if clickable {
        interactive = interactive.cursor_pointer().on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                let idx = state_click
                    .read(cx)
                    .bounds
                    .lock()
                    .ok()
                    .and_then(|g| *g)
                    .and_then(|b| resolve_radar_spoke(b, event.position, count));
                if let (Some(idx), Some(cb)) = (idx, &on_select) {
                    cb(idx, window, cx);
                }
            },
        );
    }

    div()
        .v_flex()
        .gap(px(6.0))
        .w_full()
        .child(interactive)
        .child(hover_strip(
            SharedString::from(format!("{}-tooltip", config.id)),
            tooltip_text,
            active_spoke.is_some(),
            p,
        ))
}

// ---------------------------------------------------------------------------
// 2. Signed Luck Bars & Cumulative Curve
// ---------------------------------------------------------------------------

/// Visual style of [`signed_bars`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum LuckBarStyle {
    #[default]
    SignedBars,
    Cumulative,
}

/// One data point of [`signed_bars`].
#[derive(Debug, Clone)]
pub(super) struct SignedBarPoint {
    pub value: f64,
    pub match_id: Option<Uuid>,
}

/// Configuration for [`signed_bars`].
pub(super) struct SignedBarsConfig<'a> {
    pub tooltip: &'a dyn Fn(usize, f64) -> SharedString,
    pub id: SharedString,
    pub points: Vec<SignedBarPoint>,
    pub average: Option<f64>,
    /// Right-aligned pill text on the average line (e.g. `"Avg +0.800"`).
    pub average_label: Option<SharedString>,
    pub style: LuckBarStyle,
    pub locale: Locale,
    pub on_select_match: Option<MatchSelectCallback>,
}

const SIGNED_PAD_LEFT: f32 = 54.0;
const SIGNED_PAD_RIGHT: f32 = 12.0;
const SIGNED_PAD_TOP: f32 = 12.0;
const SIGNED_PAD_BOTTOM: f32 = 16.0;

fn resolve_slot_index(
    bounds: Bounds<Pixels>,
    position: Point<Pixels>,
    pad_left: f32,
    pad_right: f32,
    count: usize,
) -> Option<usize> {
    if count == 0 || !bounds.contains(&position) {
        return None;
    }
    let plot_x = f32::from(bounds.origin.x) + pad_left;
    let plot_w = (f32::from(bounds.size.width) - pad_left - pad_right).max(1.0);
    let rel = f32::from(position.x) - plot_x;
    if rel < -6.0 || rel > plot_w + 6.0 {
        return None;
    }
    let slot = plot_w / count as f32;
    let idx = (rel / slot).floor().clamp(0.0, (count - 1) as f32) as usize;
    Some(idx)
}

/// Interactive signed bars (with crisp lollipop stems for `n <= 5`) or cumulative
/// area/line chart around zero, with inline mean pill, hover tooltip, and click-to-open-match.
pub(super) fn signed_bars(
    config: SignedBarsConfig<'_>,
    p: NeonPalette,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let count = config.points.len();
    let state = window.use_keyed_state(
        SharedString::from(format!("{}-signed-bars-hover", config.id)),
        cx,
        |_, _| ChartHoverState::default(),
    );
    let hovered = state.read(cx).hovered.filter(|&i| i < count);
    let bounds_slot = Arc::clone(&state.read(cx).bounds);
    let tooltip_text = hovered.map(|i| (config.tooltip)(i, config.points[i].value));

    let values: Vec<f64> = config.points.iter().map(|pt| pt.value).collect();
    let match_ids: Vec<Option<Uuid>> = config.points.iter().map(|pt| pt.match_id).collect();
    let average = config.average;
    let average_label = config.average_label;
    let style = config.style;
    let locale = config.locale;
    let bounds_for_paint = Arc::clone(&bounds_slot);

    let chart_canvas = canvas(
        move |bounds, _, _| {
            if let Ok(mut guard) = bounds_for_paint.lock() {
                *guard = Some(bounds);
            }
        },
        move |bounds, (), window, cx| {
            if values.is_empty() {
                return;
            }
            let plot = Bounds {
                origin: bounds.origin + point(px(SIGNED_PAD_LEFT), px(SIGNED_PAD_TOP)),
                size: size(
                    (bounds.size.width - px(SIGNED_PAD_LEFT + SIGNED_PAD_RIGHT)).max(px(10.0)),
                    (bounds.size.height - px(SIGNED_PAD_TOP + SIGNED_PAD_BOTTOM)).max(px(10.0)),
                ),
            };
            let peak = values
                .iter()
                .fold(0.0_f64, |peak, v| peak.max(v.abs()))
                .max(average.map_or(0.0, f64::abs));
            let max = nice_max(peak);
            let mid = f32::from(plot.size.height) / 2.0;
            let y_of = |value: f64| mid - (value / max) as f32 * mid;

            let grid_color = p.border.opacity(0.65);
            paint_horizontal_grid(
                &plot,
                [px(0.0), px(mid), plot.size.height],
                grid_color,
                window,
            );
            // Zero baseline slightly stronger than outer gridlines.
            line(
                point(plot.origin.x, plot.origin.y + px(mid)),
                point(plot.origin.x + plot.size.width, plot.origin.y + px(mid)),
                p.border_strong.opacity(0.65),
                1.0,
                window,
            );

            let top_lbl = format_equity(locale, max);
            let bot_lbl = format_equity(locale, -max);
            label(
                window,
                cx,
                &top_lbl,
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
                &bot_lbl,
                plot.origin + point(px(-6.0), plot.size.height - px(8.0)),
                p.muted,
                TextAlign::Right,
            );

            let slot = f32::from(plot.size.width) / values.len() as f32;
            if let Some(h_idx) = hovered {
                let hx = slot * h_idx as f32;
                window.paint_quad(fill(
                    Bounds {
                        origin: plot.origin + point(px(hx), px(0.0)),
                        size: size(px(slot.max(2.0)), plot.size.height),
                    },
                    p.accent.opacity(0.09),
                ));
            }

            match style {
                LuckBarStyle::SignedBars => {
                    let use_lollipops = values.len() <= 5;
                    let width = (slot * 0.72).clamp(2.0, 16.0);
                    for (index, &value) in values.iter().enumerate() {
                        let color = if value >= 0.0 {
                            p.success_text
                        } else {
                            p.bad_text
                        };
                        let y_val = y_of(value);
                        let is_hovered = hovered == Some(index);
                        if use_lollipops {
                            let center_x = slot * index as f32 + slot / 2.0;
                            let stem_w = if is_hovered { 4.0 } else { 3.0 };
                            let (top, bottom) = if value >= 0.0 {
                                (y_val, mid)
                            } else {
                                (mid, y_val)
                            };
                            window.paint_quad(fill(
                                Bounds {
                                    origin: plot.origin
                                        + point(px(center_x - stem_w / 2.0), px(top)),
                                    size: size(px(stem_w), px((bottom - top).max(1.5))),
                                },
                                color.opacity(0.85),
                            ));
                            let head = plot.origin + point(px(center_x), px(y_val));
                            if is_hovered {
                                paint_marker_dot(window, head, px(8.5), color.opacity(0.24), None);
                            }
                            paint_marker_dot(
                                window,
                                head,
                                px(5.5),
                                color,
                                Some((p.surface, px(1.5))),
                            );
                        } else {
                            let x = slot * index as f32 + (slot - width) / 2.0;
                            let (top, bottom) = if value >= 0.0 {
                                (y_val, mid)
                            } else {
                                (mid, y_val)
                            };
                            window.paint_quad(fill(
                                Bounds {
                                    origin: plot.origin + point(px(x), px(top)),
                                    size: size(px(width), px((bottom - top).max(1.5))),
                                },
                                if is_hovered {
                                    color
                                } else {
                                    color.opacity(0.88)
                                },
                            ));
                        }
                    }

                    if let Some(avg) = average {
                        let avg_y = y_of(avg);
                        let y = plot.origin.y + px(avg_y);
                        line(
                            point(plot.origin.x, y),
                            point(plot.origin.x + plot.size.width, y),
                            p.accent,
                            1.5,
                            window,
                        );
                        if let Some(lbl) = &average_label {
                            let clamped_y = avg_y.clamp(10.0, f32::from(plot.size.height) - 10.0);
                            paint_pill(
                                window,
                                cx,
                                lbl.as_ref(),
                                point(
                                    plot.origin.x + plot.size.width - px(2.0),
                                    plot.origin.y + px(clamped_y),
                                ),
                                p.accent,
                                p.surface,
                                p.accent.opacity(0.6),
                                TextAlign::Right,
                            );
                        }
                    }
                }
                LuckBarStyle::Cumulative => {
                    let pts: Vec<Point<Pixels>> = values
                        .iter()
                        .enumerate()
                        .map(|(i, &v)| {
                            let cx_pt = slot * i as f32 + slot / 2.0;
                            plot.origin + point(px(cx_pt), px(y_of(v)))
                        })
                        .collect();
                    let zero_y = plot.origin.y + px(mid);
                    if pts.len() >= 2 {
                        // Shaded area between cumulative curve and zero line.
                        let mut area = PathBuilder::fill();
                        area.move_to(point(pts[0].x, zero_y));
                        for &pt in &pts {
                            area.line_to(pt);
                        }
                        area.line_to(point(pts[pts.len() - 1].x, zero_y));
                        area.close();
                        if let Ok(path) = area.build() {
                            let area_color = if values.last().copied().unwrap_or(0.0) >= 0.0 {
                                p.success_text.opacity(0.14)
                            } else {
                                p.bad_text.opacity(0.14)
                            };
                            window.paint_path(path, area_color);
                        }
                        // Polyline curve.
                        let mut stroke = PathBuilder::stroke(px(2.0));
                        stroke.move_to(pts[0]);
                        for &pt in &pts[1..] {
                            stroke.line_to(pt);
                        }
                        if let Ok(path) = stroke.build() {
                            window.paint_path(path, p.accent);
                        }
                    }
                    let show_dots = pts.len() <= 30;
                    for (i, &pt) in pts.iter().enumerate() {
                        let is_hovered = hovered == Some(i);
                        if is_hovered {
                            paint_marker_dot(window, pt, px(7.0), p.accent.opacity(0.24), None);
                            paint_marker_dot(
                                window,
                                pt,
                                px(4.0),
                                p.accent,
                                Some((p.surface, px(1.25))),
                            );
                        } else if show_dots || pts.len() == 1 {
                            paint_marker_dot(
                                window,
                                pt,
                                px(if pts.len() == 1 { 5.0 } else { 2.8 }),
                                p.accent,
                                Some((p.surface, px(1.0))),
                            );
                        }
                    }
                    if let (Some(&last_val), Some(lbl)) = (values.last(), &average_label) {
                        let ly = y_of(last_val).clamp(10.0, f32::from(plot.size.height) - 10.0);
                        paint_pill(
                            window,
                            cx,
                            lbl.as_ref(),
                            point(
                                plot.origin.x + plot.size.width - px(2.0),
                                plot.origin.y + px(ly),
                            ),
                            p.accent,
                            p.surface,
                            p.accent.opacity(0.6),
                            TextAlign::Right,
                        );
                    }
                }
            }
        },
    )
    .size_full();

    let state_hover = state.clone();
    let state_move = state.clone();
    let state_click = state.clone();
    let on_select_match = config.on_select_match;
    let clickable = on_select_match.is_some();

    let mut interactive = div()
        .id(SharedString::from(format!("{}-canvas", config.id)))
        .w_full()
        .h(px(164.0))
        .on_hover(move |&inside, window, cx| {
            if !inside {
                let mut changed = false;
                state_hover.update(cx, |s, _| {
                    if s.hovered.take().is_some() {
                        changed = true;
                    }
                });
                if changed {
                    window.refresh();
                }
            }
        })
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            let next = state_move
                .read(cx)
                .bounds
                .lock()
                .ok()
                .and_then(|g| *g)
                .and_then(|b| {
                    resolve_slot_index(b, event.position, SIGNED_PAD_LEFT, SIGNED_PAD_RIGHT, count)
                });
            let mut changed = false;
            state_move.update(cx, |s, _| {
                if s.hovered != next {
                    s.hovered = next;
                    changed = true;
                }
            });
            if changed {
                window.refresh();
            }
        })
        .child(chart_canvas);

    if clickable {
        interactive = interactive.cursor_pointer().on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                let idx = state_click
                    .read(cx)
                    .bounds
                    .lock()
                    .ok()
                    .and_then(|g| *g)
                    .and_then(|b| {
                        resolve_slot_index(
                            b,
                            event.position,
                            SIGNED_PAD_LEFT,
                            SIGNED_PAD_RIGHT,
                            count,
                        )
                    });
                if let (Some(idx), Some(cb)) = (idx, &on_select_match)
                    && let Some(Some(match_id)) = match_ids.get(idx)
                {
                    cb(*match_id, window, cx);
                }
            },
        );
    }

    div()
        .v_flex()
        .gap(px(6.0))
        .w_full()
        .child(interactive)
        .child(hover_strip(
            SharedString::from(format!("{}-tooltip", config.id)),
            tooltip_text,
            hovered.is_some(),
            p,
        ))
}

// ---------------------------------------------------------------------------
// 3. Dice Roll Shares Chart
// ---------------------------------------------------------------------------

/// One of the 21 dice rolls in [`roll_shares`].
#[derive(Debug, Clone)]
pub(super) struct RollShareItem {
    pub label: String,
    pub own_share: f64,
    pub opponent_share: f64,
    pub expected_share: f64,
    pub tooltip: SharedString,
}

const ROLL_PAD_LEFT: f32 = 44.0;
const ROLL_PAD_RIGHT: f32 = 8.0;
const ROLL_PAD_TOP: f32 = 10.0;
const ROLL_PAD_BOTTOM: f32 = 22.0;

/// Interactive 21-roll paired bar chart with `0%` tick, 1-decimal ticks below `10%`,
/// `1.5px` gap between Own/Opponent bars, X-label thinning below `440px`, and hover tooltip.
pub(super) fn roll_shares(
    id: impl Into<SharedString>,
    items: Vec<RollShareItem>,
    p: NeonPalette,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let id: SharedString = id.into();
    let count = items.len();
    let state = window.use_keyed_state(
        SharedString::from(format!("{id}-roll-shares-hover")),
        cx,
        |_, _| ChartHoverState::default(),
    );
    let hovered = state.read(cx).hovered.filter(|&i| i < count);
    let bounds_slot = Arc::clone(&state.read(cx).bounds);
    let tooltip_text = hovered
        .and_then(|i| items.get(i))
        .map(|it| it.tooltip.clone());

    let paint_items = items;
    let bounds_for_paint = Arc::clone(&bounds_slot);

    let chart_canvas = canvas(
        move |bounds, _, _| {
            if let Ok(mut guard) = bounds_for_paint.lock() {
                *guard = Some(bounds);
            }
        },
        move |bounds, (), window, cx| {
            if paint_items.is_empty() {
                return;
            }
            let plot = Bounds {
                origin: bounds.origin + point(px(ROLL_PAD_LEFT), px(ROLL_PAD_TOP)),
                size: size(
                    (bounds.size.width - px(ROLL_PAD_LEFT + ROLL_PAD_RIGHT)).max(px(10.0)),
                    (bounds.size.height - px(ROLL_PAD_TOP + ROLL_PAD_BOTTOM)).max(px(10.0)),
                ),
            };
            let peak = paint_items.iter().fold(0.0_f64, |peak, it| {
                peak.max(it.own_share)
                    .max(it.opponent_share)
                    .max(it.expected_share)
            });
            let max = nice_max(peak);
            let height = f32::from(plot.size.height);
            let width_px = f32::from(plot.size.width);
            let y_of = |value: f64| height - (value / max) as f32 * height;

            let grid_color = p.border.opacity(0.65);
            paint_horizontal_grid(
                &plot,
                [px(0.0), px(height / 2.0), plot.size.height],
                grid_color,
                window,
            );
            let one_decimal = max < 0.10;
            for (fraction, y) in [(1.0, 0.0), (0.5, height / 2.0), (0.0, height)] {
                let pct = max * fraction * 100.0;
                let text = if one_decimal {
                    format!("{pct:.1}%")
                } else {
                    format!("{pct:.0}%")
                };
                label(
                    window,
                    cx,
                    &text,
                    plot.origin + point(px(-6.0), px(y - 7.0)),
                    p.muted,
                    TextAlign::Right,
                );
            }

            let slot = width_px / paint_items.len() as f32;
            let bar_gap = 1.5_f32;
            let bar_w = ((slot - 4.0 - bar_gap) / 2.0).clamp(1.5, 10.0);
            let pair_w = 2.0 * bar_w + bar_gap;
            let thin_labels = width_px < 440.0;

            for (index, item) in paint_items.iter().enumerate() {
                let slot_left = slot * index as f32;
                let is_hovered = hovered == Some(index);
                if is_hovered {
                    window.paint_quad(fill(
                        Bounds {
                            origin: plot.origin + point(px(slot_left), px(0.0)),
                            size: size(px(slot), plot.size.height),
                        },
                        p.accent.opacity(0.09),
                    ));
                }
                let left = slot_left + (slot - pair_w) / 2.0;
                for (offset, value, color) in [
                    (0.0, item.own_share, p.accent),
                    (bar_w + bar_gap, item.opponent_share, p.muted),
                ] {
                    let top = y_of(value);
                    window.paint_quad(fill(
                        Bounds {
                            origin: plot.origin + point(px(left + offset), px(top)),
                            size: size(px(bar_w), px((height - top).max(0.5))),
                        },
                        color,
                    ));
                }
                let exp_y = plot.origin.y + px(y_of(item.expected_share));
                line(
                    point(plot.origin.x + px(left - 1.5), exp_y),
                    point(plot.origin.x + px(left + pair_w + 1.5), exp_y),
                    p.warning_text,
                    2.0,
                    window,
                );
                if !thin_labels || index % 2 == 0 || is_hovered {
                    label(
                        window,
                        cx,
                        &item.label,
                        point(
                            plot.origin.x + px(slot_left + slot / 2.0),
                            plot.origin.y + plot.size.height + px(5.0),
                        ),
                        if is_hovered { p.text } else { p.muted },
                        TextAlign::Center,
                    );
                }
            }
        },
    )
    .size_full();

    let state_hover = state.clone();
    let state_move = state.clone();

    div()
        .v_flex()
        .gap(px(6.0))
        .w_full()
        .child(
            div()
                .id(SharedString::from(format!("{id}-canvas")))
                .w_full()
                .h(px(172.0))
                .on_hover(move |&inside, window, cx| {
                    if !inside {
                        let mut changed = false;
                        state_hover.update(cx, |s, _| {
                            if s.hovered.take().is_some() {
                                changed = true;
                            }
                        });
                        if changed {
                            window.refresh();
                        }
                    }
                })
                .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                    let next = state_move
                        .read(cx)
                        .bounds
                        .lock()
                        .ok()
                        .and_then(|g| *g)
                        .and_then(|b| {
                            resolve_slot_index(
                                b,
                                event.position,
                                ROLL_PAD_LEFT,
                                ROLL_PAD_RIGHT,
                                count,
                            )
                        });
                    let mut changed = false;
                    state_move.update(cx, |s, _| {
                        if s.hovered != next {
                            s.hovered = next;
                            changed = true;
                        }
                    });
                    if changed {
                        window.refresh();
                    }
                })
                .child(chart_canvas),
        )
        .child(hover_strip(
            SharedString::from(format!("{id}-tooltip")),
            tooltip_text,
            hovered.is_some(),
            p,
        ))
}

// ---------------------------------------------------------------------------
// 4. Cube Quadrant Chart
// ---------------------------------------------------------------------------

/// One point of the cube tendency quadrant. Supports 1D partial points when
/// only doubling OR only taking has sample data.
#[derive(Debug, Clone)]
pub(super) struct QuadrantPoint {
    /// Equity-loss doubling bias in `[-1, 1]`; positive doubles too early.
    pub doubling: Option<f64>,
    /// Equity-loss taking bias in `[-1, 1]`; positive takes too much.
    pub taking: Option<f64>,
    pub color: Hsla,
    pub label: String,
    /// Detailed hover tooltip (coordinates, error counts, equity loss).
    pub tooltip: Option<SharedString>,
}

/// Configuration for [`cube_quadrant`].
pub(super) struct CubeQuadrantConfig {
    pub id: SharedString,
    pub points: Vec<QuadrantPoint>,
    /// Axis end labels: `[left, right, top, bottom]`.
    pub axis_labels: [String; 4],
    pub locale: Locale,
}

#[derive(Default)]
struct QuadrantHoverState {
    hovered: Option<usize>,
    point_centers: Arc<Mutex<Vec<Point<Pixels>>>>,
}

fn format_quadrant_tick(locale: Locale, value: f64, max: f64) -> String {
    let decimals = if max < 0.2 { 2 } else { 1 };
    let sign = if value > 0.0 { "+" } else { "" };
    format!(
        "{sign}{}",
        format_decimal(locale, value, decimals, decimals)
    )
}

/// Interactive cube-tendency quadrant: doubling along x (midline left/right labels),
/// taking along y (top/bottom labels), `±max/2` & `±max` inner gridlines and ticks,
/// centered target ring at `(0, 0)`, 1D partial-point markers, and hover tooltip.
pub(super) fn cube_quadrant(
    config: CubeQuadrantConfig,
    p: NeonPalette,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let valid_points: Vec<QuadrantPoint> = config
        .points
        .into_iter()
        .filter(|pt| pt.doubling.is_some() || pt.taking.is_some())
        .collect();
    let count = valid_points.len();

    let state = window.use_keyed_state(
        SharedString::from(format!("{}-cube-quadrant-hover", config.id)),
        cx,
        |_, _| QuadrantHoverState::default(),
    );
    let hovered = state.read(cx).hovered.filter(|&i| i < count);
    let centers_slot = Arc::clone(&state.read(cx).point_centers);

    let tooltip_text = hovered.and_then(|idx| valid_points.get(idx)).map(|pt| {
        if let Some(tip) = &pt.tooltip {
            return tip.clone();
        }
        let d_str = pt.doubling.map_or_else(
            || "—".to_owned(),
            |v| format_decimal(config.locale, v, 2, 2),
        );
        let t_str = pt.taking.map_or_else(
            || "—".to_owned(),
            |v| format_decimal(config.locale, v, 2, 2),
        );
        SharedString::from(format!("{}: X {d_str} · Y {t_str}", pt.label))
    });

    let paint_points = valid_points;
    let axis_labels = config.axis_labels;
    let locale = config.locale;
    let centers_for_paint = Arc::clone(&centers_slot);

    let chart_canvas = canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let [left_lbl, right_lbl, top_lbl, bottom_lbl] = &axis_labels;
            let bw = f32::from(bounds.size.width);
            let bh = f32::from(bounds.size.height);
            let left_w = measure_text_width(window, left_lbl, LABEL_SIZE);
            let right_w = measure_text_width(window, right_lbl, LABEL_SIZE);
            let needed_side = left_w.max(right_w) + 12.0;
            let outer_side_labels = bw - 2.0 * needed_side >= 150.0;
            let pad_x = if outer_side_labels { needed_side } else { 12.0 };
            let pad_y = 24.0;
            let plot = Bounds {
                origin: bounds.origin + point(px(pad_x), px(pad_y)),
                size: size(
                    (px(bw) - px(2.0 * pad_x)).max(px(40.0)),
                    (px(bh) - px(2.0 * pad_y)).max(px(40.0)),
                ),
            };

            let peak = paint_points.iter().fold(0.10_f64, |peak, pt| {
                peak.max(pt.doubling.map_or(0.0, f64::abs))
                    .max(pt.taking.map_or(0.0, f64::abs))
            });
            let max = nice_max((peak * 1.12).min(1.0));
            let (w, h) = (f32::from(plot.size.width), f32::from(plot.size.height));
            let at = |x: f64, y: f64| {
                point(
                    plot.origin.x + px(w / 2.0 + (x / max).clamp(-1.0, 1.0) as f32 * w / 2.0),
                    plot.origin.y + px(h / 2.0 - (y / max).clamp(-1.0, 1.0) as f32 * h / 2.0),
                )
            };

            // Plot background & outer border.
            window.paint_quad(quad(
                plot,
                Corners::all(px(4.0)),
                p.surface_alt,
                px(1.0),
                p.border,
                BorderStyle::Solid,
            ));

            // Subtle ±max/2 inner gridlines.
            let grid_color = p.border.opacity(0.65);
            for frac in [-0.5_f64, 0.5] {
                let v = max * frac;
                line(at(-max, v), at(max, v), grid_color, 1.0, window);
                line(at(v, -max), at(v, max), grid_color, 1.0, window);
            }

            // Main zero axes.
            line(at(-max, 0.0), at(max, 0.0), p.border_strong, 1.0, window);
            line(at(0.0, -max), at(0.0, max), p.border_strong, 1.0, window);

            // Centered target ring at (0, 0).
            let origin_pt = at(0.0, 0.0);
            stroked_circle(origin_pt, 14.0, p.border_strong.opacity(0.55), 1.0, window);
            stroked_circle(origin_pt, 4.0, p.border_strong.opacity(0.7), 1.0, window);

            // Numeric scale ticks (±max/2, ±max).
            for frac in [-1.0_f64, -0.5, 0.5, 1.0] {
                let val = max * frac;
                let tick = format_quadrant_tick(locale, val, max);
                let x_pt = at(val, 0.0);
                let x_align = if frac <= -0.99 {
                    TextAlign::Left
                } else if frac >= 0.99 {
                    TextAlign::Right
                } else {
                    TextAlign::Center
                };
                let x_nudge = if frac <= -0.99 {
                    3.0
                } else if frac >= 0.99 {
                    -3.0
                } else {
                    0.0
                };
                paint_axis_label(
                    window,
                    cx,
                    &tick,
                    point(x_pt.x + px(x_nudge), origin_pt.y + px(3.0)),
                    px(9.5),
                    FontWeight::NORMAL,
                    p.muted.opacity(0.85),
                    x_align,
                );

                let y_pt = at(0.0, val);
                let y_nudge = if frac >= 0.99 {
                    2.0
                } else if frac <= -0.99 {
                    -13.0
                } else {
                    -6.0
                };
                paint_axis_label(
                    window,
                    cx,
                    &tick,
                    point(origin_pt.x + px(4.0), y_pt.y + px(y_nudge)),
                    px(9.5),
                    FontWeight::NORMAL,
                    p.muted.opacity(0.85),
                    TextAlign::Left,
                );
            }

            // Collision-free axis labels: top & bottom centered, left & right at horizontal midline.
            let line_h = LABEL_SIZE * 1.25;
            label(
                window,
                cx,
                top_lbl,
                point(plot.origin.x + px(w / 2.0), plot.origin.y - px(18.0)),
                p.muted,
                TextAlign::Center,
            );
            label(
                window,
                cx,
                bottom_lbl,
                point(
                    plot.origin.x + px(w / 2.0),
                    plot.origin.y + plot.size.height + px(5.0),
                ),
                p.muted,
                TextAlign::Center,
            );
            if outer_side_labels {
                let mid_y = plot.origin.y + px(h / 2.0 - line_h / 2.0);
                label(
                    window,
                    cx,
                    left_lbl,
                    point(plot.origin.x - px(8.0), mid_y),
                    p.muted,
                    TextAlign::Right,
                );
                label(
                    window,
                    cx,
                    right_lbl,
                    point(plot.origin.x + plot.size.width + px(8.0), mid_y),
                    p.muted,
                    TextAlign::Left,
                );
            } else {
                // Inset midline pills when the container is narrow.
                let pill_y = origin_pt.y - px(14.0);
                paint_pill(
                    window,
                    cx,
                    left_lbl,
                    point(plot.origin.x + px(4.0), pill_y),
                    p.muted,
                    p.surface.opacity(0.9),
                    p.border,
                    TextAlign::Left,
                );
                paint_pill(
                    window,
                    cx,
                    right_lbl,
                    point(plot.origin.x + plot.size.width - px(4.0), pill_y),
                    p.muted,
                    p.surface.opacity(0.9),
                    p.border,
                    TextAlign::Right,
                );
            }

            // Compute point centers (1D partial points sit on their known axis at 0 on the missing axis).
            let centers: Vec<Point<Pixels>> = paint_points
                .iter()
                .map(|pt| at(pt.doubling.unwrap_or(0.0), pt.taking.unwrap_or(0.0)))
                .collect();
            if let Ok(mut guard) = centers_for_paint.lock() {
                *guard = centers.clone();
            }

            let mut taken: Vec<Bounds<Pixels>> = centers
                .iter()
                .map(|center| Bounds {
                    origin: *center - point(px(7.0), px(7.0)),
                    size: size(px(14.0), px(14.0)),
                })
                .collect();

            for (index, (pt, &center)) in paint_points.iter().zip(&centers).enumerate() {
                let is_hovered = hovered == Some(index);
                let is_partial = pt.doubling.is_none() || pt.taking.is_none();
                if pt.taking.is_none() {
                    // Doubling-only 1D partial indicator along x.
                    line(
                        point(center.x, plot.origin.y + px(8.0)),
                        point(center.x, plot.origin.y + plot.size.height - px(8.0)),
                        pt.color.opacity(0.32),
                        1.25,
                        window,
                    );
                } else if pt.doubling.is_none() {
                    // Taking-only 1D partial indicator along y.
                    line(
                        point(plot.origin.x + px(8.0), center.y),
                        point(plot.origin.x + plot.size.width - px(8.0), center.y),
                        pt.color.opacity(0.32),
                        1.25,
                        window,
                    );
                }
                if is_hovered {
                    paint_marker_dot(window, center, px(9.0), pt.color.opacity(0.24), None);
                }
                if is_partial {
                    // Hollow ringed marker distinguishes 1D partial points from full 2D points.
                    paint_marker_dot(
                        window,
                        center,
                        px(5.0),
                        p.surface,
                        Some((pt.color, px(2.0))),
                    );
                } else {
                    paint_marker_dot(
                        window,
                        center,
                        px(if is_hovered { 6.0 } else { 5.0 }),
                        pt.color,
                        Some((p.surface, px(1.5))),
                    );
                }
            }

            for (index, (pt, &center)) in paint_points.iter().zip(&centers).enumerate() {
                let width = px(measure_text_width(window, &pt.label, LABEL_SIZE).max(16.0));
                let spots = [
                    (point(px(9.0), px(-7.0)), TextAlign::Left),
                    (point(px(-9.0), px(-7.0)), TextAlign::Right),
                    (point(px(0.0), px(-22.0)), TextAlign::Center),
                    (point(px(0.0), px(9.0)), TextAlign::Center),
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
                    area.left() >= plot.left()
                        && area.right() <= plot.right()
                        && area.top() >= plot.top()
                        && area.bottom() <= plot.bottom()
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
    .size_full();

    let state_hover = state.clone();
    let state_move = state.clone();

    div()
        .v_flex()
        .gap(px(6.0))
        .w_full()
        .min_w(px(280.0))
        .child(
            div()
                .id(SharedString::from(format!("{}-canvas", config.id)))
                .w_full()
                .h(px(250.0))
                .on_hover(move |&inside, window, cx| {
                    if !inside {
                        let mut changed = false;
                        state_hover.update(cx, |s, _| {
                            if s.hovered.take().is_some() {
                                changed = true;
                            }
                        });
                        if changed {
                            window.refresh();
                        }
                    }
                })
                .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                    let next = state_move
                        .read(cx)
                        .point_centers
                        .lock()
                        .ok()
                        .and_then(|centers| {
                            centers
                                .iter()
                                .enumerate()
                                .filter_map(|(i, c)| {
                                    let d = f32::from(event.position.x - c.x)
                                        .hypot(f32::from(event.position.y - c.y));
                                    (d <= 28.0).then_some((i, d))
                                })
                                .min_by(|a, b| a.1.total_cmp(&b.1))
                                .map(|(i, _)| i)
                        });
                    let mut changed = false;
                    state_move.update(cx, |s, _| {
                        if s.hovered != next {
                            s.hovered = next;
                            changed = true;
                        }
                    });
                    if changed {
                        window.refresh();
                    }
                })
                .child(chart_canvas),
        )
        .child(hover_strip(
            SharedString::from(format!("{}-tooltip", config.id)),
            tooltip_text,
            hovered.is_some(),
            p,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configure_app;
    use crate::local_state::LocalUiState;
    use crate::theme::NeonTheme;
    use gpui_kit::{AppContext, Context, Render, WindowOptions, test::TestWindowExt};

    #[test]
    fn scales_round_up_to_a_readable_maximum() {
        assert_eq!(nice_max(0.0), 1.0);
        assert_eq!(nice_max(7.3), 10.0);
        assert_eq!(nice_max(11.0), 20.0);
        assert_eq!(nice_max(0.042), 0.05);
        assert_eq!(nice_max(2.2), 2.5);
    }

    #[test]
    fn radar_scale_caps_extreme_outliers_only_when_enabled() {
        let with_outlier = [
            Some(4.0),
            Some(5.2),
            Some(6.1),
            Some(7.0),
            Some(8.0),
            Some(9.2),
            Some(10.0),
            Some(49.1),
        ];
        assert_eq!(radar_scale_max(&with_outlier, true), 10.0);
        assert_eq!(radar_scale_max(&with_outlier, false), 50.0);

        let balanced = [
            Some(4.0),
            Some(5.5),
            Some(6.5),
            Some(7.5),
            Some(8.5),
            Some(9.5),
            Some(10.5),
            Some(12.0),
        ];
        assert_eq!(radar_scale_max(&balanced, true), 20.0);
        assert_eq!(radar_scale_max(&balanced, false), 20.0);
    }

    #[gpui_kit::test]
    fn interactive_charts_render_all_modes_and_partial_quadrant_points(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        struct ChartsHost;
        impl Render for ChartsHost {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let p = NeonTheme::current_palette(cx);
                let locale = Locale::De;
                div()
                    .v_flex()
                    .gap(px(8.0))
                    .child(radar(
                        RadarConfig {
                            id: "test-radar".into(),
                            labels: vec![
                                "Eröffnung".into(),
                                "Rennen (Kontakt)".into(),
                                "Angriff".into(),
                                "Blockade".into(),
                                "Anker".into(),
                                "Reines Rennen".into(),
                                "Doppeln".into(),
                                "Annehmen".into(),
                            ],
                            tooltips: Vec::new(),
                            series: vec![RadarSeries {
                                name: "Spieler".into(),
                                values: vec![
                                    Some(4.0),
                                    Some(5.5),
                                    Some(6.0),
                                    Some(7.0),
                                    Some(6.5),
                                    Some(4.5),
                                    Some(8.0),
                                    Some(49.1),
                                ],
                                color: p.accent,
                                filled: true,
                            }],
                            capped: true,
                            selected_index: Some(1),
                            locale,
                            on_select: None,
                        },
                        p,
                        window,
                        cx,
                    ))
                    .child(cube_quadrant(
                        CubeQuadrantConfig {
                            id: "test-quadrant".into(),
                            points: vec![
                                QuadrantPoint {
                                    doubling: Some(0.35),
                                    taking: Some(-0.2),
                                    color: p.accent,
                                    label: "Spieler".into(),
                                    tooltip: Some("D +0.35 · T -0.20".into()),
                                },
                                QuadrantPoint {
                                    doubling: Some(-0.4),
                                    taking: None,
                                    color: p.muted,
                                    label: "Gegner".into(),
                                    tooltip: None,
                                },
                                QuadrantPoint {
                                    doubling: None,
                                    taking: Some(0.6),
                                    color: p.warning_text,
                                    label: "Vergleich".into(),
                                    tooltip: None,
                                },
                            ],
                            axis_labels: [
                                "Doppelt spät".into(),
                                "Doppelt früh".into(),
                                "Nimmt zu oft an".into(),
                                "Passt zu oft".into(),
                            ],
                            locale,
                        },
                        p,
                        window,
                        cx,
                    ))
                    .child(signed_bars(
                        SignedBarsConfig {
                            tooltip: &|i, _| format!("Match {}", i + 1).into(),
                            id: "test-luck-lollipop".into(),
                            points: vec![
                                SignedBarPoint {
                                    value: 0.45,
                                    match_id: Some(Uuid::new_v4()),
                                },
                                SignedBarPoint {
                                    value: -0.25,
                                    match_id: Some(Uuid::new_v4()),
                                },
                            ],
                            average: Some(0.10),
                            average_label: Some("Avg +0.100".into()),
                            style: LuckBarStyle::SignedBars,
                            locale,
                            on_select_match: None,
                        },
                        p,
                        window,
                        cx,
                    ))
                    .child(signed_bars(
                        SignedBarsConfig {
                            tooltip: &|i, _| format!("Match {}", i + 1).into(),
                            id: "test-luck-cumulative".into(),
                            points: vec![
                                SignedBarPoint {
                                    value: 0.45,
                                    match_id: Some(Uuid::new_v4()),
                                },
                                SignedBarPoint {
                                    value: 0.20,
                                    match_id: Some(Uuid::new_v4()),
                                },
                            ],
                            average: None,
                            average_label: Some("Kum +0.200".into()),
                            style: LuckBarStyle::Cumulative,
                            locale,
                            on_select_match: None,
                        },
                        p,
                        window,
                        cx,
                    ))
                    .child(roll_shares(
                        "test-rolls",
                        vec![
                            RollShareItem {
                                label: "65".into(),
                                own_share: 0.058,
                                opponent_share: 0.052,
                                expected_share: 2.0 / 36.0,
                                tooltip: "65".into(),
                            },
                            RollShareItem {
                                label: "66".into(),
                                own_share: 0.031,
                                opponent_share: 0.025,
                                expected_share: 1.0 / 36.0,
                                tooltip: "66".into(),
                            },
                        ],
                        p,
                        window,
                        cx,
                    ))
            }
        }

        let (window, _) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                configure_app(LocalUiState::default(), false, cx);
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| ChartsHost))
            })
            .unwrap();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
        })
        .unwrap();
    }
}
