//! Main-window policy. All bounds here are display-local outer frames in logical points.
#[cfg(target_os = "macos")]
mod macos;
#[cfg(test)]
mod tests;

use crate::local_state::{LocalUiState, WindowBoundsPref};
use gpui_kit::{
    App, BorrowAppContext, Bounds, Context, DisplayId, Global, Pixels, Size, Window, WindowBounds,
    point, px, size,
};
use serde::{Deserialize, Serialize};
use std::{cell::Cell, path::PathBuf, rc::Rc};

type Frame = Bounds<Pixels>;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Laptop14,
    Laptop16,
    Desktop24,
    Desktop27,
    Desktop32,
    Ultrawide,
    Custom,
    #[default]
    #[serde(other)]
    Unlimited,
}

impl Preset {
    pub const ALL: [Self; 8] = [
        Self::Unlimited,
        Self::Laptop14,
        Self::Laptop16,
        Self::Desktop24,
        Self::Desktop27,
        Self::Desktop32,
        Self::Ultrawide,
        Self::Custom,
    ];

    pub fn dimensions(self) -> Option<[u32; 2]> {
        Some(match self {
            Self::Laptop14 => [1280, 800],
            Self::Laptop16 => [1440, 900],
            Self::Desktop24 => [1600, 900],
            Self::Desktop27 => [1920, 1080],
            Self::Desktop32 => [2240, 1260],
            Self::Ultrawide => [2560, 1280],
            Self::Custom | Self::Unlimited => return None,
        })
    }
}

/// Width and height can each be unrestricted. Retain the last Custom pair independently.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSizePref {
    pub preset: Preset,
    pub custom: Option<[Option<u32>; 2]>,
}

impl WindowSizePref {
    pub fn sanitize(&mut self) {
        if let Some(limits) = &mut self.custom {
            for (limit, minimum) in limits.iter_mut().zip(dimensions(minimum_frame())) {
                *limit = limit.map(|value| value.max(minimum));
            }
        } else if self.preset == Preset::Custom {
            self.preset = Preset::Unlimited;
        }
    }

    pub fn limits(self) -> [Option<u32>; 2] {
        if self.preset == Preset::Custom {
            self.custom.unwrap_or_default()
        } else {
            self.preset
                .dimensions()
                .map(|pair| pair.map(Some))
                .unwrap_or_default()
        }
    }

    pub fn effective(self, available: Size<Pixels>) -> Size<Pixels> {
        let [w, h] = self.limits();
        size(
            w.map_or(available.width, |v| px(v as f32)),
            h.map_or(available.height, |v| px(v as f32)),
        )
        .max(&minimum_frame())
        .min(&available)
    }
}

pub fn minimum_content() -> Size<Pixels> {
    size(px(1200.), px(720.))
}

pub fn minimum_frame() -> Size<Pixels> {
    #[cfg(target_os = "macos")]
    if let Some(frame) = macos::minimum_frame() {
        return frame;
    }
    minimum_content()
}

pub fn dimensions(s: Size<Pixels>) -> [u32; 2] {
    [s.width, s.height].map(|n| f32::from(n).round() as u32)
}

fn fit(frame: Frame, usable: Frame, maximum: Size<Pixels>, center: bool) -> Frame {
    let size = frame.size.max(&minimum_frame()).min(&maximum);
    if center {
        return Bounds::centered_at(usable.center(), size);
    }
    let origin = point(
        frame
            .origin
            .x
            .clamp(usable.origin.x, usable.right() - size.width),
        frame
            .origin
            .y
            .clamp(usable.origin.y, usable.bottom() - size.height),
    );
    Bounds::new(origin, size)
}

/// AppKit may round a centered origin to the closest device pixel.
fn matches_zoom(actual: Frame, expected: Frame) -> bool {
    let offset = actual.origin - expected.origin;
    actual.size == expected.size
        && f32::from(offset.x).abs() <= 0.5
        && f32::from(offset.y).abs() <= 0.5
}

fn frame(pref: WindowBoundsPref) -> Frame {
    Bounds::new(
        point(px(pref.x), px(pref.y)),
        size(px(pref.width), px(pref.height)),
    )
}

fn preference(bounds: Frame, maximized: bool) -> WindowBoundsPref {
    WindowBoundsPref {
        x: bounds.origin.x.into(),
        y: bounds.origin.y.into(),
        width: bounds.size.width.into(),
        height: bounds.size.height.into(),
        maximized,
    }
}

fn initial_frame(state: &LocalUiState, usable: Frame, disconnected: bool) -> Frame {
    let maximum = state.window_size.effective(usable.size);
    if let Some(saved) = state.window_bounds.and_then(WindowBoundsPref::sanitized) {
        if saved.maximized && !disconnected {
            if let Some(zoomed) = state.window_zoomed {
                return fit(frame(zoomed), usable, maximum, false);
            }
            return Bounds::centered_at(usable.center(), maximum);
        }
        fit(frame(saved), usable, maximum, disconnected)
    } else {
        fit(crate::initial_window_bounds(usable), usable, maximum, true)
    }
}

pub fn opening(state: &LocalUiState, cx: &App) -> (WindowBounds, Option<DisplayId>) {
    let saved = state.window_display.and_then(|id| {
        cx.displays()
            .into_iter()
            .find(|display| display.uuid().ok() == Some(id))
    });
    let missing = state.window_display.is_some() && saved.is_none();
    let display = saved.or_else(|| cx.primary_display());
    let usable = display.as_ref().map_or_else(
        || Bounds::new(Default::default(), size(px(1440.), px(900.))),
        |d| d.visible_bounds(),
    );
    let mut bounds = initial_frame(state, usable, missing);
    // GPUI takes content size on creation but reports the outer frame afterwards.
    let content = minimum_content();
    let outer = minimum_frame();
    bounds.size.width -= outer.width - content.width;
    bounds.size.height -= outer.height - content.height;
    (WindowBounds::Windowed(bounds), display.map(|d| d.id()))
}

pub fn current(window: &Window) -> Frame {
    match window.window_bounds() {
        WindowBounds::Fullscreen(b) | WindowBounds::Windowed(b) | WindowBounds::Maximized(b) => b,
    }
}

pub fn available(window: &Window, cx: &App) -> Frame {
    window
        .display(cx)
        .or_else(|| cx.primary_display())
        .map_or_else(|| current(window), |d| d.visible_bounds())
}

/// On Zoom the stored frame is the normal window to return to, including across relaunch.
fn toggle_zoom(
    current: Frame,
    saved: Option<WindowBoundsPref>,
    usable: Frame,
    maximum: Size<Pixels>,
) -> (Frame, WindowBoundsPref) {
    if let Some(saved) = saved.filter(|p| p.maximized) {
        let restored = fit(frame(saved), usable, maximum, false);
        (restored, preference(restored, false))
    } else {
        (
            Bounds::centered_at(usable.center(), maximum),
            preference(current, true),
        )
    }
}

struct WindowSession {
    path: PathBuf,
    // Ignore synchronous AppKit callbacks while setting a frame or transitioning to fullscreen.
    changing: Rc<Cell<bool>>,
}

impl Global for WindowSession {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Open,
    Bounds,
    Display,
    Apply,
    Zoom,
    ExitFullscreen,
}

fn next_frame(
    change: Change,
    actual: Frame,
    state: &LocalUiState,
    usable: Frame,
    maximum: Size<Pixels>,
    disconnected: bool,
) -> (Frame, WindowBoundsPref) {
    if change == Change::Zoom {
        return toggle_zoom(actual, state.window_bounds, usable, maximum);
    }
    // Keep an in-progress drag across displays free. Raising a limit must also
    // leave a window spanning two displays exactly where the user placed it.
    let oversized = actual.size.width > maximum.width || actual.size.height > maximum.height;
    let target = if !disconnected && !oversized && matches!(change, Change::Bounds | Change::Apply)
    {
        actual
    } else {
        fit(actual, usable, maximum, disconnected)
    };
    // An Apply may change both the size and the center of the zoomed frame.
    // Only a subsequent manual move or resize cancels the return trip.
    let zoomed = state.window_bounds.filter(|saved| {
        saved.maximized
            && !disconnected
            && (matches!(
                change,
                Change::Open | Change::Apply | Change::ExitFullscreen
            ) || state
                .window_zoomed
                .is_some_and(|expected| matches_zoom(actual, frame(expected))))
    });
    (target, zoomed.unwrap_or_else(|| preference(target, false)))
}

pub fn install(window: &mut Window, path: PathBuf, cx: &mut Context<crate::AppShell>) {
    let changing = Rc::new(Cell::new(false));
    cx.set_global(WindowSession {
        path,
        changing: changing.clone(),
    });
    #[cfg(target_os = "macos")]
    let observers = macos::observe_window(window, changing, cx);
    let handle = window.window_handle();
    let displays = cx.observe_displays(move |event, cx| {
        if matches!(event, gpui_kit::DisplayEvent::Removed(_)) {
            let _ = handle.update(cx, |_, window, cx| sync(window, Change::Display, cx));
        }
    });
    cx.on_release(move |_, _| {
        drop(displays);
        #[cfg(target_os = "macos")]
        drop(observers);
    })
    .detach();
    cx.observe_window_display(window, |_, window, cx| sync(window, Change::Display, cx))
        .detach();
    cx.observe_window_bounds(window, |_, window, cx| sync(window, Change::Bounds, cx))
        .detach();
    sync(window, Change::Open, cx);
}

pub fn zoom(window: &mut Window, cx: &mut App) {
    sync(window, Change::Zoom, cx);
}

pub fn apply(window: &mut Window, cx: &mut App) {
    sync(window, Change::Apply, cx);
}

fn sync(window: &mut Window, change: Change, cx: &mut App) {
    let Some(session) = cx.try_global::<WindowSession>() else {
        return;
    };
    if session.changing.get() || window.is_fullscreen() {
        return;
    }
    let state = cx.global::<LocalUiState>();
    let saved = state.window_bounds;
    let previous = state.window_display;
    let display = window.display(cx).or_else(|| cx.primary_display());
    let Some(display) = display else { return };
    let mut id = display.uuid().ok();
    let disconnected = previous.is_some_and(|uuid| {
        Some(uuid) != id && !cx.displays().iter().any(|d| d.uuid().ok() == Some(uuid))
    });
    let display = if disconnected {
        let primary = cx.primary_display().unwrap_or(display);
        id = primary.uuid().ok();
        primary
    } else {
        display
    };
    let usable = display.visible_bounds();
    let maximum = state.window_size.effective(usable.size);
    let actual = current(window);
    let (target, normal) = next_frame(change, actual, state, usable, maximum, disconnected);
    let zoomed = normal.maximized.then(|| preference(target, false));

    #[cfg(target_os = "macos")]
    macos::enforce(
        window,
        maximum,
        (target != actual || disconnected).then_some(target),
        disconnected,
        session.changing.clone(),
        cx,
    );
    if saved != Some(normal) || previous != id || state.window_zoomed != zoomed {
        let path = session.path.clone();
        cx.update_global::<LocalUiState, _>(|state, _| {
            state.window_bounds = normal.sanitized();
            state.window_zoomed = zoomed;
            state.window_display = id;
            state.save_debounced(path);
        });
    }
}
