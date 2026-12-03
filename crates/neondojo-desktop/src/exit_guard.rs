//! Asks a window's view before the app quits or the window closes, so unsaved
//! edits get a Save / Don't Save / Cancel prompt instead of being dropped.
//!
//! ⌘Q, the Quit and Close Window menu items, ⌘W and the window's close button
//! all end up here. A Dock "Quit" or logout terminates the app without asking:
//! GPUI does not implement `applicationShouldTerminate:`.
use crate::local_state::LocalUiState;
use gpui_kit::{AnyWindowHandle, App, Global, Window};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExitIntent {
    Quit,
    CloseWindow,
}

/// Returns `false` to keep the window open. The guard then owns the follow-up,
/// such as a prompt that later calls [`finish`].
type Guard = Rc<dyn Fn(ExitIntent, &mut Window, &mut App) -> bool>;

#[derive(Default)]
struct ExitGuards(Vec<(AnyWindowHandle, Guard)>);

impl Global for ExitGuards {}

/// Registers `guard` for `window`, including its close button.
pub(crate) fn install(
    window: &mut Window,
    guard: impl Fn(ExitIntent, &mut Window, &mut App) -> bool + 'static,
    cx: &mut App,
) {
    let handle = window.window_handle();
    let open = cx.windows();
    let guards = cx.default_global::<ExitGuards>();
    guards
        .0
        .retain(|(window, _)| *window != handle && open.contains(window));
    guards.0.push((handle, Rc::new(guard)));
    window.on_window_should_close(cx, |window, cx| allows(ExitIntent::CloseWindow, window, cx));
}

/// Whether `window` may close now or take part in quitting.
pub(crate) fn allows(intent: ExitIntent, window: &mut Window, cx: &mut App) -> bool {
    let handle = window.window_handle();
    let guard = cx.try_global::<ExitGuards>().and_then(|guards| {
        guards
            .0
            .iter()
            .find(|(window, _)| *window == handle)
            .map(|(_, guard)| guard.clone())
    });
    guard.is_none_or(|guard| guard(intent, window, cx))
}

/// Whether every open window allows quitting. Stops at the first window that
/// asks, so only one prompt is open at a time.
pub(crate) fn may_quit(cx: &mut App) -> bool {
    cx.windows().into_iter().all(|handle| {
        handle
            .update(cx, |_, window, cx| allows(ExitIntent::Quit, window, cx))
            .unwrap_or(true)
    })
}

/// Closes `window` once its guard allows it. Deferred, because an action
/// dispatched from the window arrives while the window is borrowed.
pub(crate) fn request_close(window: AnyWindowHandle, cx: &mut App) {
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, cx| {
            if allows(ExitIntent::CloseWindow, window, cx) {
                window.remove_window();
            }
        });
    });
}

/// Quits after every window allowed it.
pub(crate) fn quit(cx: &mut App) {
    LocalUiState::flush_pending_saves();
    cx.quit();
}

/// Completes an exit that a guard confirmed after a prompt. Quitting asks the
/// other windows again.
pub(crate) fn finish(intent: ExitIntent, window: &mut Window, cx: &mut App) {
    match intent {
        ExitIntent::CloseWindow => window.remove_window(),
        ExitIntent::Quit => {
            let handle = window.window_handle();
            cx.defer(move |cx| {
                let others_allow = cx
                    .windows()
                    .into_iter()
                    .filter(|window| *window != handle)
                    .all(|window| {
                        window
                            .update(cx, |_, window, cx| allows(ExitIntent::Quit, window, cx))
                            .unwrap_or(true)
                    });
                if others_allow {
                    quit(cx);
                }
            });
        }
    }
}
