//! Custom GPUI `canvas()` Rating Trend chart.
//!
//! Draws:
//! - Decision-weighted adjustable rolling total PR solid curve (`palette.accent`)
//! - Long-dashed adjustable rolling checker PR mean (neutral cyan series color)
//! - Short-dashed adjustable rolling cube PR mean (neutral indigo series color)
//! - Per-match PR scatter markers, gridlines, 11px Y-axis tick labels, and active crosshair
//! - Interactive hover (`on_mouse_move` + `on_hover` exit clear), click (`on_mouse_down` ->
//!   [`RatingTrendEvent::OpenMatch`]), keyboard (`Left` / `Right` / `Home` / `End` / `Enter` /
//!   `Escape`), multi-profile header selector, and a tabular-numeral tooltip bar with
//!   optional opponent/score context and an **Open match** action.

use crate::i18n::current_locale;
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt, ResolvedMode, RgbHex};
use crate::ui::action_button::ActionButton;
use crate::ui::chart::{
    paint_axis_label, paint_horizontal_grid, paint_line_series, paint_marker_dot,
};
use crate::ui::icons::ActionIconName;
use gpui_kit::StatefulInteractiveElement;
use gpui_kit::{
    App, Bounds, Context, EventEmitter, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, LineCap, LineJoin, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, PathBuilder, PathStyle, Pixels, Point, Render, SharedString,
    StrokeOptions, Styled, TestSupportExt, TextAlign, Window,
    base::StyledExt,
    canvas,
    component::{radio::RadioGroup, tooltip::Tooltip},
    div, fill, point,
    prelude::FluentBuilder,
    px, size,
};
use neondojo::player_directory::PlayerRatingPoint;
use neondojo_i18n::{I18n, Locale, Param, format_pr};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// Rolling window size in matches for the rating trend average.
pub const RATING_WINDOW: usize = 10;
const WINDOWS: [usize; 4] = [5, RATING_WINDOW, 25, 50];

/// Events emitted by [`PlayerRatingTrendView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RatingTrendEvent {
    /// User clicked a match point, pressed Enter on a selected point, or clicked
    /// the tooltip's "Open match" button.
    OpenMatch(Uuid),
    ProfileChanged,
}

/// Optional per-match context (opponent name & formatted score) displayed in
/// the rating trend tooltip when available.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RatingPointContext {
    pub opponent_name: Option<String>,
    pub score_label: Option<String>,
}

/// Non-evaluative series color for Checker PR (cool cyan/teal; keeps green/red
/// strictly evaluative across all 10 NeonDojo palettes).
fn checker_series_color(p: NeonPalette) -> Hsla {
    match p.mode {
        ResolvedMode::Light => RgbHex(0x0e7490).to_hsla(),
        ResolvedMode::Dark => RgbHex(0x67e8f9).to_hsla(),
    }
}

/// Non-evaluative series color for Cube PR (neutral indigo; paired with short
/// dash pattern so Checker vs Cube stay distinct in grayscale as well).
fn cube_series_color(p: NeonPalette) -> Hsla {
    match p.mode {
        ResolvedMode::Light => RgbHex(0x5b50a6).to_hsla(),
        ResolvedMode::Dark => RgbHex(0xb8a8ff).to_hsla(),
    }
}

/// Computes the decision-weighted rolling average PR over up to `window` recent matches.
/// Falls back to an unweighted mean when total decisions in the window is `<= 0`.
pub fn rolling_ratings(points: &[PlayerRatingPoint], window: usize) -> Vec<f64> {
    let win = window.max(1);
    let mut out = Vec::with_capacity(points.len());
    for i in 0..points.len() {
        let start = i.saturating_sub(win - 1);
        let slice = &points[start..=i];
        let total_decisions: i64 = slice.iter().map(|pt| pt.decisions.max(0)).sum();
        let avg = if total_decisions > 0 {
            let weighted: f64 = slice
                .iter()
                .map(|pt| pt.value * (pt.decisions.max(0) as f64))
                .sum();
            weighted / (total_decisions as f64)
        } else {
            let sum: f64 = slice.iter().map(|pt| pt.value).sum();
            sum / (slice.len() as f64)
        };
        out.push(avg);
    }
    out
}

/// Computes the unweighted rolling mean of optional values over up to `window` recent matches.
pub fn rolling_mean(values: &[Option<f64>], window: usize) -> Vec<Option<f64>> {
    let win = window.max(1);
    let mut out = Vec::with_capacity(values.len());
    for i in 0..values.len() {
        let start = i.saturating_sub(win - 1);
        let mut sum = 0.0;
        let mut count = 0usize;
        for v in values[start..=i].iter().flatten() {
            sum += *v;
            count += 1;
        }
        out.push((count > 0).then(|| sum / (count as f64)));
    }
    out
}

/// Pure geometric projection for the rating trend chart, independent of GPUI rendering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrendChartGeometry {
    pub width: f32,
    pub height: f32,
    pub pad_left: f32,
    pub pad_right: f32,
    pub pad_top: f32,
    pub pad_bottom: f32,
    pub count: usize,
    pub y_max: f64,
}

impl TrendChartGeometry {
    pub const PAD_LEFT: f32 = 42.0;
    pub const PAD_RIGHT: f32 = 16.0;
    pub const PAD_TOP: f32 = 12.0;
    pub const PAD_BOTTOM: f32 = 22.0;

    /// Computes a clean 5-unit rounded ceiling `max(5.0, ceil(max_val / 5.0) * 5.0)`
    /// across raw values, rolling averages, checker means, and cube means.
    pub fn compute_y_max(
        points: &[PlayerRatingPoint],
        averages: &[f64],
        checker: &[Option<f64>],
        cube: &[Option<f64>],
    ) -> f64 {
        let mut peak = 1.0_f64;
        for pt in points {
            if pt.value.is_finite() {
                peak = peak.max(pt.value);
            }
        }
        for &v in averages {
            if v.is_finite() {
                peak = peak.max(v);
            }
        }
        for v in checker.iter().chain(cube.iter()).flatten() {
            if v.is_finite() {
                peak = peak.max(*v);
            }
        }
        ((peak / 5.0).ceil() * 5.0).max(5.0)
    }

    pub fn new(width: f32, height: f32, count: usize, y_max: f64) -> Self {
        Self {
            width: width.max(Self::PAD_LEFT + Self::PAD_RIGHT + 10.0),
            height: height.max(Self::PAD_TOP + Self::PAD_BOTTOM + 10.0),
            pad_left: Self::PAD_LEFT,
            pad_right: Self::PAD_RIGHT,
            pad_top: Self::PAD_TOP,
            pad_bottom: Self::PAD_BOTTOM,
            count,
            y_max: y_max.max(5.0),
        }
    }

    pub fn plot_width(&self) -> f32 {
        (self.width - self.pad_left - self.pad_right).max(1.0)
    }

    pub fn plot_height(&self) -> f32 {
        (self.height - self.pad_top - self.pad_bottom).max(1.0)
    }

    /// Maps point index `0..count` into local X pixel coordinate.
    pub fn x_at(&self, index: usize) -> f32 {
        if self.count <= 1 {
            return self.pad_left + self.plot_width() / 2.0;
        }
        let frac = (index.min(self.count - 1) as f32) / ((self.count - 1) as f32);
        self.pad_left + frac * self.plot_width()
    }

    /// Maps PR value `0.0..=y_max` into local Y pixel coordinate (0 at bottom, y_max at top).
    pub fn y_at(&self, value: f64) -> f32 {
        let clamped = value.clamp(0.0, self.y_max);
        let frac = (clamped / self.y_max) as f32;
        self.pad_top + (1.0 - frac) * self.plot_height()
    }

    /// Resolves the nearest point index for a local X coordinate inside the chart.
    pub fn nearest_point_index(&self, local_x: f32) -> Option<usize> {
        if self.count == 0 {
            return None;
        }
        if self.count == 1 {
            return Some(0);
        }
        let rel = ((local_x - self.pad_left) / self.plot_width()).clamp(0.0, 1.0);
        let idx = (rel * ((self.count - 1) as f32)).round() as usize;
        Some(idx.min(self.count - 1))
    }
}

/// Splits a polyline into `(start, end)` dash segments along cumulative arc length.
pub fn dashed_polyline_segments(
    pts: &[(f32, f32)],
    dash_len: f32,
    gap_len: f32,
) -> Vec<((f32, f32), (f32, f32))> {
    if pts.len() < 2 || dash_len <= 0.0 {
        return Vec::new();
    }
    let pattern = dash_len + gap_len.max(0.0);
    let mut out = Vec::new();
    let mut phase = 0.0_f32;

    for pair in pts.windows(2) {
        let (x0, y0) = pair[0];
        let (x1, y1) = pair[1];
        let dx = x1 - x0;
        let dy = y1 - y0;
        let seg_len = dx.hypot(dy);
        if seg_len <= 1e-4 {
            continue;
        }
        let ux = dx / seg_len;
        let uy = dy / seg_len;
        let mut cursor = 0.0_f32;

        while cursor < seg_len {
            let in_dash = phase < dash_len;
            let remaining_in_phase = if in_dash {
                dash_len - phase
            } else {
                pattern - phase
            };
            let step = remaining_in_phase.min(seg_len - cursor);
            if in_dash && step > 1e-3 {
                let a = (x0 + ux * cursor, y0 + uy * cursor);
                let b = (x0 + ux * (cursor + step), y0 + uy * (cursor + step));
                out.push((a, b));
            }
            cursor += step;
            phase = (phase + step) % pattern;
        }
    }
    out
}

/// Computes next selected point index for keyboard navigation (`left`, `right`, `home`, `end`, `escape`).
pub fn step_selection_index(current: Option<usize>, count: usize, key: &str) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match key {
        "left" => Some(match current {
            Some(i) => i.saturating_sub(1),
            None => count - 1,
        }),
        "right" => Some(match current {
            Some(i) => (i + 1).min(count - 1),
            None => 0,
        }),
        "home" => Some(0),
        "end" => Some(count - 1),
        "escape" => None,
        _ => current,
    }
}

/// Picks the index of the profile with the most rated matches (ties broken by first appearance).
fn default_profile_index(profiles: &[(String, Vec<PlayerRatingPoint>)]) -> usize {
    profiles
        .iter()
        .enumerate()
        .max_by_key(|(idx, (_, pts))| (pts.len(), std::cmp::Reverse(*idx)))
        .map_or(0, |(idx, _)| idx)
}

/// Interactive GPUI `canvas()` chart showing rolling PR trend (total, checker, cube)
/// with mouse hover, click-to-open-match, keyboard navigation, and optional
/// multi-profile selector in the chart header.
pub struct PlayerRatingTrendView {
    id: SharedString,
    profiles: Vec<(String, Vec<PlayerRatingPoint>)>,
    active_profile_idx: usize,
    rolling_window: usize,
    profile_label: String,
    visible_series: [bool; 3],
    points: Arc<[PlayerRatingPoint]>,
    averages: Arc<[f64]>,
    checker_averages: Arc<[Option<f64>]>,
    cube_averages: Arc<[Option<f64>]>,
    y_max: f64,
    match_contexts: HashMap<Uuid, RatingPointContext>,
    selected_index: Option<usize>,
    hovered_index: Option<usize>,
    focus_handle: FocusHandle,
    last_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
}

impl EventEmitter<RatingTrendEvent> for PlayerRatingTrendView {}

impl PlayerRatingTrendView {
    pub fn new(
        id: impl Into<SharedString>,
        profile_label: String,
        points: Vec<PlayerRatingPoint>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::from_profiles(id, vec![(profile_label, points)], cx)
    }

    /// Creates a trend view supporting multiple analysis profiles, defaulting to
    /// the profile with the most rated matches.
    pub fn from_profiles(
        id: impl Into<SharedString>,
        profiles: Vec<(String, Vec<PlayerRatingPoint>)>,
        cx: &mut Context<Self>,
    ) -> Self {
        let active_idx = default_profile_index(&profiles);
        let mut view = Self {
            id: id.into(),
            profiles,
            active_profile_idx: active_idx,
            visible_series: [true; 3],
            profile_label: String::new(),
            points: Arc::from([]),
            averages: Arc::from([]),
            checker_averages: Arc::from([]),
            cube_averages: Arc::from([]),
            y_max: 5.0,
            match_contexts: HashMap::new(),
            selected_index: None,
            hovered_index: None,
            rolling_window: RATING_WINDOW,
            focus_handle: cx.focus_handle(),
            last_bounds: Arc::new(Mutex::new(None)),
        };
        view.recompute_active_series();
        view
    }

    /// Replaces the available profile series in place, preserving the currently
    /// chosen profile when it is still present, or otherwise selecting the one
    /// with the most rated matches.
    pub fn set_profiles(
        &mut self,
        profiles: Vec<(String, Vec<PlayerRatingPoint>)>,
        cx: &mut Context<Self>,
    ) {
        let prev_label = self.profile_label.clone();
        self.profiles = profiles;
        self.active_profile_idx = self
            .profiles
            .iter()
            .position(|(label, _)| label == &prev_label)
            .unwrap_or_else(|| default_profile_index(&self.profiles));
        self.selected_index = None;
        self.hovered_index = None;
        self.recompute_active_series();
        cx.notify();
    }

    /// Updates optional per-match metadata (opponent name & score) shown in the tooltip.
    pub fn set_match_contexts(
        &mut self,
        contexts: HashMap<Uuid, RatingPointContext>,
        cx: &mut Context<Self>,
    ) {
        if self.match_contexts != contexts {
            self.match_contexts = contexts;
            cx.notify();
        }
    }

    pub fn select_profile(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.profiles.len() && self.active_profile_idx != index {
            self.active_profile_idx = index;
            self.selected_index = None;
            self.hovered_index = None;
            self.recompute_active_series();
            cx.emit(RatingTrendEvent::ProfileChanged);
            cx.notify();
        }
    }

    pub fn selected_profile(&self) -> &str {
        &self.profile_label
    }

    pub fn points(&self) -> &[PlayerRatingPoint] {
        &self.points
    }

    fn recompute_active_series(&mut self) {
        if let Some((label, pts)) = self.profiles.get(self.active_profile_idx) {
            self.profile_label = label.clone();
            self.points = pts.clone().into();
        } else {
            self.profile_label.clear();
            self.points = Arc::from([]);
        }
        self.averages = rolling_ratings(&self.points, self.rolling_window).into();
        let checker_raw: Vec<Option<f64>> = self.points.iter().map(|p| p.checker_value).collect();
        let cube_raw: Vec<Option<f64>> = self.points.iter().map(|p| p.cube_value).collect();
        self.checker_averages = rolling_mean(&checker_raw, self.rolling_window).into();
        self.cube_averages = rolling_mean(&cube_raw, self.rolling_window).into();
        self.y_max = TrendChartGeometry::compute_y_max(
            &self.points,
            &self.averages,
            &self.checker_averages,
            &self.cube_averages,
        );
    }

    pub fn active_index(&self) -> Option<usize> {
        self.hovered_index.or(self.selected_index)
    }

    pub fn set_selected_index(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        self.selected_index = index.map(|i| i.min(self.points.len().saturating_sub(1)));
        cx.notify();
    }

    pub fn handle_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let normalized = key.to_ascii_lowercase();
        match normalized.as_str() {
            "enter" | "return" => {
                if let Some(idx) = self.active_index()
                    && let Some(pt) = self.points.get(idx)
                {
                    cx.emit(RatingTrendEvent::OpenMatch(pt.match_id));
                    return true;
                }
                return false;
            }
            _ => {}
        }
        let mapped = match normalized.as_str() {
            "left" | "arrowleft" => "left",
            "right" | "arrowright" => "right",
            "home" => "home",
            "end" => "end",
            "escape" => "escape",
            _ => return false,
        };
        let base = self.selected_index.or(self.hovered_index);
        self.hovered_index = None;
        self.selected_index = step_selection_index(base, self.points.len(), mapped);
        cx.notify();
        true
    }

    fn resolve_mouse_index(&self, position: Point<Pixels>) -> Option<usize> {
        let bounds = (*self.last_bounds.lock().ok()?)?;
        if !bounds.contains(&position) {
            return None;
        }
        let geom = TrendChartGeometry::new(
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
            self.points.len(),
            self.y_max,
        );
        let local_x = f32::from(position.x - bounds.origin.x);
        geom.nearest_point_index(local_x)
    }

    fn render_tooltip(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let active = self
            .active_index()
            .or_else(|| (!self.points.is_empty()).then_some(self.points.len() - 1));
        let Some(idx) = active else {
            return div().into_any_element();
        };
        let pt = &self.points[idx];
        let avg = self.averages[idx];
        let chk_avg = self.checker_averages[idx];
        let cube_avg = self.cube_averages[idx];
        let is_pinned = self.active_index().is_some();
        let match_id = pt.match_id;
        let ctx = self.match_contexts.get(&match_id);
        let checker_color = checker_series_color(p);
        let cube_color = cube_series_color(p);

        let metric_pill = |label: SharedString, value: String, color: Hsla| {
            div()
                .h_flex()
                .items_center()
                .gap(px(5.0))
                .px(px(7.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .bg(p.surface)
                .border_1()
                .border_color(p.border)
                .child(div().text_meta().text_color(p.muted).child(label))
                .child(
                    div()
                        .text_label()
                        .tabular_nums()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color)
                        .child(value),
                )
        };

        let mut left_info = div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .text_label()
                    .tabular_nums()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(format!(
                        "#{} · {}",
                        idx + 1,
                        crate::i18n::format_match_date_medium(locale, pt.date)
                    )),
            );

        if let Some(meta) = ctx {
            if let Some(opp) = &meta.opponent_name {
                left_info = left_info.child(
                    div()
                        .text_label()
                        .text_color(p.text)
                        .child(format!("vs {opp}")),
                );
            }
            if let Some(score) = &meta.score_label {
                left_info = left_info.child(
                    div()
                        .text_meta()
                        .tabular_nums()
                        .text_color(p.muted)
                        .child(score.clone()),
                );
            }
        }

        left_info = left_info.child(div().text_meta().tabular_nums().text_color(p.muted).child(
            I18n::format(
                locale,
                "player-insights",
                "decisionsCount",
                &[("count", Param::from(pt.decisions))],
            ),
        ));

        let mut metrics = div().h_flex().items_center().gap(px(6.0)).flex_wrap();
        metrics = metrics
            .child(metric_pill(
                I18n::t(locale, "player-directory", "prColumn").into(),
                format_pr(locale, pt.value),
                p.text,
            ))
            .child(metric_pill(
                I18n::t(locale, "player-directory", "prTrendTotal").into(),
                format_pr(locale, avg),
                p.accent,
            ));

        if let Some(c) = chk_avg.or(pt.checker_value) {
            metrics = metrics.child(metric_pill(
                I18n::t(locale, "player-directory", "prTrendChecker").into(),
                format_pr(locale, c),
                checker_color,
            ));
        }
        if let Some(cu) = cube_avg.or(pt.cube_value) {
            metrics = metrics.child(metric_pill(
                I18n::t(locale, "player-directory", "prTrendCube").into(),
                format_pr(locale, cu),
                cube_color,
            ));
        }

        let open_ent = cx.entity().downgrade();
        metrics = metrics.child(
            ActionButton::new(SharedString::from(format!("{}-open-match", self.id)))
                .icon(ActionIconName::Open)
                .label(I18n::t(locale, "player-directory", "openMatch"))
                .ghost()
                .palette(p)
                .on_click(move |_, _, cx| {
                    let _ = open_ent.update(cx, |_, cx| {
                        cx.emit(RatingTrendEvent::OpenMatch(match_id));
                    });
                }),
        );

        div()
            .id(SharedString::from(format!("{}-tooltip", self.id)))
            .test_support()
            .h_flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .flex_wrap()
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(if is_pinned { p.accent } else { p.border })
            .bg(p.surface_alt)
            .child(left_info)
            .child(metrics)
            .into_any_element()
    }
}

impl Focusable for PlayerRatingTrendView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[derive(Clone)]
struct ChartPaintState {
    visible_series: [bool; 3],
    points: Arc<[PlayerRatingPoint]>,
    averages: Arc<[f64]>,
    checker_averages: Arc<[Option<f64>]>,
    cube_averages: Arc<[Option<f64>]>,
    y_max: f64,
    active_index: Option<usize>,
    palette: NeonPalette,
    locale: Locale,
}

#[derive(Clone, Copy)]
enum LegendStroke {
    Solid,
    LongDash,
    ShortDash,
}

impl Render for PlayerRatingTrendView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let has_checker = self.checker_averages.iter().any(|v| v.is_some());
        let has_cube = self.cube_averages.iter().any(|v| v.is_some());
        let checker_color = checker_series_color(p);
        let cube_color = cube_series_color(p);

        let paint_state = ChartPaintState {
            visible_series: self.visible_series,
            points: self.points.clone(),
            averages: self.averages.clone(),
            checker_averages: self.checker_averages.clone(),
            cube_averages: self.cube_averages.clone(),
            y_max: self.y_max,
            active_index: self.active_index(),
            palette: p,
            locale,
        };
        let bounds_slot = Arc::clone(&self.last_bounds);

        let chart_canvas = canvas(
            move |bounds, _window, _cx| {
                if let Ok(mut guard) = bounds_slot.lock() {
                    *guard = Some(bounds);
                }
                paint_state
            },
            move |bounds, state, window, cx| {
                paint_rating_trend_canvas(bounds, &state, window, cx);
            },
        )
        .size_full();

        let entity = cx.entity().clone();
        let ent_move = entity.clone();
        let ent_hover = entity.clone();
        let ent_down = entity.clone();
        let ent_key = entity.clone();
        let focus = self.focus_handle.clone();

        let legend_item = |label: SharedString, color: Hsla, style: LegendStroke| {
            let swatch = match style {
                LegendStroke::Solid => div()
                    .w(px(14.0))
                    .h(px(2.5))
                    .rounded(px(1.0))
                    .bg(color)
                    .into_any_element(),
                LegendStroke::LongDash => div()
                    .h_flex()
                    .items_center()
                    .gap(px(2.5))
                    .child(div().w(px(6.0)).h(px(2.0)).bg(color))
                    .child(div().w(px(6.0)).h(px(2.0)).bg(color))
                    .into_any_element(),
                LegendStroke::ShortDash => div()
                    .h_flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(div().w(px(3.0)).h(px(2.0)).bg(color))
                    .child(div().w(px(3.0)).h(px(2.0)).bg(color))
                    .child(div().w(px(3.0)).h(px(2.0)).bg(color))
                    .into_any_element(),
            };
            let idx = match style {
                LegendStroke::Solid => 0,
                LegendStroke::LongDash => 1,
                LegendStroke::ShortDash => 2,
            };
            let ent = entity.downgrade();
            gpui_kit::base::Button::new(SharedString::from(format!("{}-series-{idx}", self.id)))
                .aria_selected(self.visible_series[idx])
                .accessibility_label(label.clone())
                .opacity(if self.visible_series[idx] { 1. } else { 0.55 })
                .on_click(move |_, _, cx| {
                    let _ = ent.update(cx, |v, cx| {
                        v.visible_series[idx] = !v.visible_series[idx];
                        cx.notify();
                    });
                })
                .h_flex()
                .items_center()
                .gap(px(6.0))
                .child(swatch)
                .child(div().text_meta().text_color(p.muted).child(label))
        };

        let hint_text: SharedString = I18n::format(
            locale,
            "player-directory",
            "prTrendHint",
            &[("count", Param::from(self.rolling_window as i64))],
        )
        .into();

        let owner = entity.downgrade();
        let smoothing = RadioGroup::horizontal(SharedString::from(format!("{}-window", self.id)))
            .flex_none()
            .selected_index(WINDOWS.iter().position(|&n| n == self.rolling_window))
            .children(WINDOWS.map(|n| n.to_string()))
            .on_change(move |&index, _, cx| {
                if let Some(&size) = WINDOWS.get(index) {
                    let _ = owner.update(cx, |chart, cx| {
                        chart.rolling_window = size;
                        chart.recompute_active_series();
                        cx.notify();
                    });
                }
            });
        let profile_selector = (self.profiles.len() > 1).then(|| {
            let sel_ent = entity.downgrade();
            RadioGroup::horizontal(SharedString::from(format!("{}-profile-selector", self.id)))
                .flex_none()
                .selected_index(Some(self.active_profile_idx))
                .children(
                    self.profiles
                        .iter()
                        .map(|(label, pts)| format!("{label} ({})", pts.len())),
                )
                .on_change(move |&index, _, cx| {
                    let _ = sel_ent.update(cx, |chart, cx| chart.select_profile(index, cx));
                })
        });

        let title = if self.profiles.len() > 1 || self.profile_label.is_empty() {
            I18n::t(locale, "player-directory", "prTrend").to_owned()
        } else {
            format!(
                "{} · {}",
                I18n::t(locale, "player-directory", "prTrend"),
                self.profile_label
            )
        };

        div()
            .id(self.id.clone())
            .test_support()
            .v_flex()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .shadow(p.card_shadow())
            // Title + profile selector + legend bar
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .flex_wrap()
                    .child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_panel()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(title),
                            )
                            .when_some(profile_selector, |this, sel| this.child(sel))
                            .child(
                                div()
                                    .h_flex()
                                    .gap(px(6.))
                                    .items_center()
                                    .child(div().text_meta().text_color(p.muted).child(I18n::t(
                                        locale,
                                        "player-directory",
                                        "rollingWindow",
                                    )))
                                    .child(smoothing),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("{}-hint", self.id)))
                                    .text_meta()
                                    .text_color(p.muted)
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(hint_text.clone()).build(window, cx)
                                    })
                                    .child(I18n::format(
                                        locale,
                                        "player-directory",
                                        "prTrendHint",
                                        &[("count", Param::from(self.rolling_window as i64))],
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(legend_item(
                                I18n::t(locale, "player-directory", "prTrendTotal").into(),
                                p.accent,
                                LegendStroke::Solid,
                            ))
                            .when(has_checker, |this| {
                                this.child(legend_item(
                                    I18n::t(locale, "player-directory", "prTrendChecker").into(),
                                    checker_color,
                                    LegendStroke::LongDash,
                                ))
                            })
                            .when(has_cube, |this| {
                                this.child(legend_item(
                                    I18n::t(locale, "player-directory", "prTrendCube").into(),
                                    cube_color,
                                    LegendStroke::ShortDash,
                                ))
                            }),
                    ),
            )
            // Interactive canvas area
            .child(
                div()
                    .id(SharedString::from(format!("{}-canvas", self.id)))
                    .role(gpui_kit::accesskit::Role::Figure)
                    .aria_label(I18n::t(locale, "player-directory", "prTrend"))
                    .track_focus(&focus.tab_stop(true))
                    .tab_index(0)
                    .w_full()
                    .h(px(184.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface_alt)
                    .focus_visible(move |s| s.border_2().border_color(p.accent))
                    .cursor_pointer()
                    .on_hover(move |&hovered, _window, cx| {
                        if !hovered {
                            ent_hover.update(cx, |chart, cx| {
                                if chart.hovered_index.take().is_some() {
                                    cx.notify();
                                }
                            });
                        }
                    })
                    .on_mouse_move(move |event: &MouseMoveEvent, _window, cx| {
                        ent_move.update(cx, |chart, cx| {
                            let next = chart.resolve_mouse_index(event.position);
                            if chart.hovered_index != next {
                                chart.hovered_index = next;
                                cx.notify();
                            }
                        });
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        move |event: &MouseDownEvent, window, cx| {
                            ent_down.update(cx, |chart, cx| {
                                window.focus(&chart.focus_handle, cx);
                                if let Some(idx) = chart.resolve_mouse_index(event.position) {
                                    chart.selected_index = Some(idx);
                                    chart.hovered_index = Some(idx);
                                    if event.click_count >= 2
                                        && let Some(pt) = chart.points.get(idx)
                                    {
                                        cx.emit(RatingTrendEvent::OpenMatch(pt.match_id));
                                    }
                                    cx.notify();
                                }
                            });
                        },
                    )
                    .on_key_down(move |event: &KeyDownEvent, _window, cx| {
                        let key = event.keystroke.key.clone();
                        ent_key.update(cx, |chart, cx| {
                            if chart.handle_key(&key, cx) {
                                cx.stop_propagation();
                            }
                        });
                    })
                    .child(chart_canvas),
            )
            // Tabular-numeral tooltip card
            .child(self.render_tooltip(p, locale, cx))
    }
}

fn paint_rating_trend_canvas(
    bounds: Bounds<Pixels>,
    s: &ChartPaintState,
    window: &mut Window,
    cx: &mut App,
) {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if w < 20.0 || h < 20.0 || s.points.is_empty() {
        return;
    }
    let geom = TrendChartGeometry::new(w, h, s.points.len(), s.y_max);
    let p = s.palette;
    let checker_color = checker_series_color(p);
    let cube_color = cube_series_color(p);
    let ox = f32::from(bounds.origin.x);
    let oy = f32::from(bounds.origin.y);
    let to_pt = |lx: f32, ly: f32| point(px(ox + lx), px(oy + ly));

    let plot_bounds = Bounds {
        origin: to_pt(geom.pad_left, geom.pad_top),
        size: size(px(geom.plot_width()), px(geom.plot_height())),
    };

    // Horizontal gridlines & 11px Y-axis labels (0, y_max/2, y_max)
    let grid_color = p.border.opacity(0.65);
    let y_offsets: Vec<Pixels> = [0.0_f64, 0.5, 1.0]
        .iter()
        .map(|&frac| px(geom.y_at(s.y_max * frac) - geom.pad_top))
        .collect();
    paint_horizontal_grid(&plot_bounds, y_offsets, grid_color, window);

    for frac in [0.0_f64, 0.5, 1.0] {
        let val = s.y_max * frac;
        let ly = geom.y_at(val);
        let label = format!("{val:.0}");
        paint_axis_label(
            window,
            cx,
            &label,
            to_pt(geom.pad_left - 6.0, ly - 6.0),
            px(11.0),
            FontWeight::NORMAL,
            p.muted,
            TextAlign::Right,
        );
    }

    // X-axis first/last date labels (11px)
    if let (Some(first), Some(last)) = (s.points.first(), s.points.last()) {
        let first_label = crate::i18n::format_match_date_medium(s.locale, first.date);
        let last_label = crate::i18n::format_match_date_medium(s.locale, last.date);
        let label_y = geom.height - 15.0;
        paint_axis_label(
            window,
            cx,
            &first_label,
            to_pt(geom.pad_left, label_y),
            px(11.0),
            FontWeight::NORMAL,
            p.muted,
            TextAlign::Left,
        );
        paint_axis_label(
            window,
            cx,
            &last_label,
            to_pt(geom.width - geom.pad_right, label_y),
            px(11.0),
            FontWeight::NORMAL,
            p.muted,
            TextAlign::Right,
        );
    }

    // Per-match scatter dots
    let mut dot_color = p.muted;
    dot_color.a = 0.45;
    for (idx, pt) in s.points.iter().enumerate() {
        let cx_pt = to_pt(geom.x_at(idx), geom.y_at(pt.value));
        paint_marker_dot(window, cx_pt, px(2.6), dot_color, None);
    }

    // Long-dashed checker PR rolling mean
    if s.visible_series[1] {
        paint_dashed_optional_series(
            window,
            &geom,
            ox,
            oy,
            &s.checker_averages,
            checker_color,
            1.75,
            7.0,
            4.0,
        );
    }
    // Short-dashed cube PR rolling mean
    if s.visible_series[2] {
        paint_dashed_optional_series(
            window,
            &geom,
            ox,
            oy,
            &s.cube_averages,
            cube_color,
            1.75,
            2.5,
            3.5,
        );
    }
    // Solid decision-weighted adjustable rolling total PR curve
    if s.visible_series[0] && s.averages.len() >= 2 {
        let local_pts: Vec<(f32, f32)> = s
            .averages
            .iter()
            .enumerate()
            .map(|(idx, &avg)| {
                (
                    geom.x_at(idx) - geom.pad_left,
                    geom.y_at(avg) - geom.pad_top,
                )
            })
            .collect();
        paint_line_series(&plot_bounds, local_pts, p.accent, px(2.25), window);
    }

    // Active hover/selected crosshair + halo markers
    if let Some(idx) = s.active_index
        && idx < s.points.len()
    {
        let lx = geom.x_at(idx);
        let mut guide = p.accent;
        guide.a = 0.35;
        let guide_bounds = Bounds {
            origin: to_pt(lx, geom.pad_top),
            size: size(px(1.0), px(geom.plot_height())),
        };
        window.paint_quad(fill(guide_bounds, guide));

        // Raw match PR highlight
        let raw_pt = to_pt(lx, geom.y_at(s.points[idx].value));
        paint_marker_dot(window, raw_pt, px(3.5), p.text, Some((p.surface, px(1.0))));

        // Checker rolling highlight
        if s.visible_series[1]
            && let Some(c) = s.checker_averages[idx]
        {
            paint_marker_dot(
                window,
                to_pt(lx, geom.y_at(c)),
                px(3.5),
                checker_color,
                Some((p.surface, px(1.0))),
            );
        }
        // Cube rolling highlight
        if s.visible_series[2]
            && let Some(cu) = s.cube_averages[idx]
        {
            paint_marker_dot(
                window,
                to_pt(lx, geom.y_at(cu)),
                px(3.5),
                cube_color,
                Some((p.surface, px(1.0))),
            );
        }
        // Total rolling highlight with halo
        if !s.visible_series[0] {
            return;
        }
        let avg_pt = to_pt(lx, geom.y_at(s.averages[idx]));
        let mut halo = p.accent;
        halo.a = 0.25;
        paint_marker_dot(window, avg_pt, px(7.5), halo, None);
        paint_marker_dot(
            window,
            avg_pt,
            px(4.2),
            p.accent,
            Some((p.surface, px(1.5))),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_dashed_optional_series(
    window: &mut Window,
    geom: &TrendChartGeometry,
    ox: f32,
    oy: f32,
    series: &[Option<f64>],
    color: Hsla,
    width: f32,
    dash_len: f32,
    gap_len: f32,
) {
    let mut run: Vec<(f32, f32)> = Vec::new();
    let flush = |window: &mut Window, run: &mut Vec<(f32, f32)>| {
        if run.len() >= 2 {
            for ((x0, y0), (x1, y1)) in dashed_polyline_segments(run, dash_len, gap_len) {
                let mut builder =
                    PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
                        line_width: width,
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Round,
                        miter_limit: 4.0,
                    }));
                builder.move_to(point(px(ox + x0), px(oy + y0)));
                builder.line_to(point(px(ox + x1), px(oy + y1)));
                if let Ok(path) = builder.build() {
                    window.paint_path(path, color);
                }
            }
        }
        run.clear();
    };

    for (idx, val) in series.iter().enumerate() {
        if let Some(v) = val {
            run.push((geom.x_at(idx), geom.y_at(*v)));
        } else {
            flush(window, &mut run);
        }
    }
    flush(window, &mut run);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configure_app;
    use crate::local_state::LocalUiState;
    use chrono::NaiveDate;
    use gpui_kit::{AppContext, WindowOptions, test::TestWindowExt};
    use uuid::Uuid;

    fn pt(
        day: u32,
        value: f64,
        decisions: i64,
        checker: Option<f64>,
        cube: Option<f64>,
    ) -> PlayerRatingPoint {
        PlayerRatingPoint {
            contribution: Default::default(),
            match_id: Uuid::new_v4(),
            date: NaiveDate::from_ymd_opt(2026, 3, day).unwrap().into(),
            profile: "gnubg-2ply".into(),
            value,
            decisions,
            checker_value: checker,
            cube_value: cube,
        }
    }

    #[test]
    fn rolling_ratings_weights_by_decision_count_over_window() {
        let pts = vec![
            pt(1, 2.0, 100, Some(1.5), Some(3.0)),
            pt(2, 6.0, 300, Some(5.5), None),
            pt(3, 10.0, 100, Some(9.0), Some(11.0)),
        ];
        let avg2 = rolling_ratings(&pts, 2);
        assert!((avg2[0] - 2.0).abs() < 1e-6);
        assert!((avg2[1] - 5.0).abs() < 1e-6);
        assert!((avg2[2] - 7.0).abs() < 1e-6);

        let avg10 = rolling_ratings(&pts, RATING_WINDOW);
        assert!((avg10[2] - 6.0).abs() < 1e-6);

        let zero = vec![pt(1, 4.0, 0, None, None), pt(2, 8.0, 0, None, None)];
        let z_avg = rolling_ratings(&zero, 10);
        assert!((z_avg[1] - 6.0).abs() < 1e-6);
    }

    #[test]
    fn rolling_mean_skips_missing_optional_values() {
        let values = vec![Some(2.0), None, Some(6.0), None];
        let means = rolling_mean(&values, 2);
        assert_eq!(means[0], Some(2.0));
        assert_eq!(means[1], Some(2.0));
        assert_eq!(means[2], Some(6.0));
        assert_eq!(means[3], Some(6.0));

        let all_none = rolling_mean(&[None, None], 10);
        assert_eq!(all_none, vec![None, None]);
    }

    #[test]
    fn geometry_projects_axes_dashes_and_nearest_point_cleanly() {
        let pts = vec![
            pt(1, 3.2, 50, Some(2.5), Some(4.0)),
            pt(2, 11.8, 60, Some(10.0), Some(14.2)),
            pt(3, 5.0, 80, Some(4.8), Some(5.2)),
        ];
        let avg = rolling_ratings(&pts, RATING_WINDOW);
        let chk = rolling_mean(
            &pts.iter().map(|p| p.checker_value).collect::<Vec<_>>(),
            RATING_WINDOW,
        );
        let cub = rolling_mean(
            &pts.iter().map(|p| p.cube_value).collect::<Vec<_>>(),
            RATING_WINDOW,
        );
        let y_max = TrendChartGeometry::compute_y_max(&pts, &avg, &chk, &cub);
        assert_eq!(y_max, 15.0);

        let geom = TrendChartGeometry::new(400.0, 200.0, 3, y_max);
        assert!((geom.x_at(0) - TrendChartGeometry::PAD_LEFT).abs() < 1e-4);
        assert!((geom.x_at(2) - (400.0 - TrendChartGeometry::PAD_RIGHT)).abs() < 1e-4);
        assert!((geom.y_at(y_max) - TrendChartGeometry::PAD_TOP).abs() < 1e-4);
        assert!((geom.y_at(0.0) - (200.0 - TrendChartGeometry::PAD_BOTTOM)).abs() < 1e-4);

        assert_eq!(geom.nearest_point_index(geom.x_at(0)), Some(0));
        assert_eq!(geom.nearest_point_index(geom.x_at(1) + 2.0), Some(1));
        assert_eq!(geom.nearest_point_index(999.0), Some(2));

        let dashes = dashed_polyline_segments(&[(0.0, 0.0), (25.0, 0.0)], 6.0, 4.0);
        assert_eq!(dashes.len(), 3);
        assert!((dashes[0].1.0 - 6.0).abs() < 1e-3);
        assert!((dashes[1].0.0 - 10.0).abs() < 1e-3);
        assert!((dashes[2].1.0 - 25.0).abs() < 1e-3);
    }

    #[test]
    fn keyboard_navigation_steps_and_clears_selection() {
        assert_eq!(step_selection_index(None, 5, "left"), Some(4));
        assert_eq!(step_selection_index(None, 5, "right"), Some(0));
        assert_eq!(step_selection_index(Some(2), 5, "left"), Some(1));
        assert_eq!(step_selection_index(Some(0), 5, "left"), Some(0));
        assert_eq!(step_selection_index(Some(4), 5, "right"), Some(4));
        assert_eq!(step_selection_index(Some(2), 5, "home"), Some(0));
        assert_eq!(step_selection_index(Some(2), 5, "end"), Some(4));
        assert_eq!(step_selection_index(Some(2), 5, "escape"), None);
    }

    #[gpui_kit::test]
    async fn rating_trend_renders_emits_open_match_and_defaults_to_largest_profile(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });
        let small = vec![pt(1, 5.0, 50, None, None), pt(2, 6.0, 50, None, None)];
        let large = vec![
            pt(1, 4.5, 100, Some(3.8), Some(6.0)),
            pt(2, 6.2, 120, Some(5.5), Some(7.5)),
            pt(3, 3.9, 90, Some(3.4), Some(5.0)),
        ];
        let expected_first = large[0].match_id;
        let expected_last = large[2].match_id;
        let (window, view) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, move |_window, cx| {
                    cx.new(|cx| {
                        PlayerRatingTrendView::from_profiles(
                            "test-trend",
                            vec![("1-ply".into(), small), ("2-ply".into(), large)],
                            cx,
                        )
                    })
                })
            })
            .expect("open trend window");

        let opened = Arc::new(Mutex::new(Vec::new()));
        cx.update(|cx| {
            let opened = Arc::clone(&opened);
            cx.subscribe(&view, move |_, event: &RatingTrendEvent, _| {
                let RatingTrendEvent::OpenMatch(id) = event else {
                    return;
                };
                opened.lock().unwrap().push(*id);
            })
            .detach();
        });

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("test-trend").visible());
            assert!(window.find("test-trend-tooltip").visible());
            window.within("test-trend-window").click(2usize, cx);
            window.render_frame(cx);
            assert_eq!(view.read(cx).rolling_window, 25);
            assert_eq!(view.read(cx).selected_profile(), "2-ply");

            view.update(cx, |chart, cx| {
                assert!(chart.handle_key("right", cx));
                assert_eq!(chart.active_index(), Some(0));
                assert!(chart.handle_key("enter", cx));
                assert!(chart.handle_key("right", cx));
                assert_eq!(chart.active_index(), Some(1));
                assert!(chart.handle_key("left", cx));
                assert_eq!(chart.active_index(), Some(0));
                assert!(chart.handle_key("end", cx));
                assert_eq!(chart.active_index(), Some(2));
                assert!(chart.handle_key("escape", cx));
                assert_eq!(chart.active_index(), None);
            });
            window.render_frame(cx);
            // Clicking the tooltip Open match button emits for the latest match when unpinned.
            window.click("test-trend-open-match", cx);
        })
        .expect("update trend window");

        assert_eq!(*opened.lock().unwrap(), vec![expected_first, expected_last]);
    }
}
