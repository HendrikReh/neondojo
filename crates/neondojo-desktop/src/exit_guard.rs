//! Asks a window's view before the app quits or the window closes, so unsaved
//! edits get a Save / Don't Save / Cancel prompt instead of being dropped.
//!
//! ⌘Q, the Quit and Close Window menu items, ⌘W and the window's close button
//! all end up here. A Dock "Quit" or logout terminates the app without asking:
//! GPUI does not implement `applicationShouldTerminate:`.
use crate::app_context::{DesktopAppContext, shutdown_core_runtime};
use crate::local_state::LocalUiState;
use crate::tokio_bridge::TokioBridge;
use gpui_kit::{AnyWindowHandle, App, BorrowAppContext, Global, Window};
use std::{future::Future, rc::Rc, time::Instant};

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

/// Set while the backend shuts down before quitting.
struct Quitting;

impl Global for Quitting {}

/// Quits after every window allowed it.
///
/// GPUI gives `on_app_quit` handlers only 200 ms, too little for the backend
/// to stop its workers, return their job leases and end engine processes. The
/// app therefore hides, waits for that shutdown (at most its own 5 s budget),
/// and quits afterwards. Further quit requests in the meantime are ignored.
pub(crate) fn quit(cx: &mut App) {
    let runtime = cx
        .has_global::<DesktopAppContext>()
        .then(|| cx.update_global::<DesktopAppContext, _>(|ctx, _| ctx.take_runtime_for_shutdown()))
        .flatten();
    let shutdown = runtime.and_then(|runtime| {
        cx.has_global::<TokioBridge>()
            .then(|| TokioBridge::handle(cx).spawn(shut_down(runtime)))
    });
    quit_after(shutdown, cx, PLATFORM);
}

async fn shut_down(runtime: std::sync::Arc<neondojo::runtime::CoreRuntime>) {
    let started = Instant::now();
    shutdown_core_runtime(runtime).await;
    tracing::info!(
        elapsed_ms = started.elapsed().as_millis() as u64,
        "Backend shut down before quitting"
    );
}

/// The platform calls that end the app, replaceable in tests.
#[derive(Clone, Copy)]
struct Platform {
    hide: fn(&App),
    quit: fn(&App),
}

const PLATFORM: Platform = Platform {
    hide: App::hide,
    quit: App::quit,
};

fn quit_after<F>(shutdown: Option<F>, cx: &mut App, platform: Platform)
where
    F: Future + 'static,
{
    if cx.has_global::<Quitting>() {
        return;
    }
    LocalUiState::flush_pending_saves();
    let Some(shutdown) = shutdown else {
        (platform.quit)(cx);
        return;
    };
    cx.set_global(Quitting);
    (platform.hide)(cx);
    cx.spawn(async move |cx| {
        shutdown.await;
        cx.update(|cx| (platform.quit)(cx));
    })
    .detach();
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        static FINISHED: Cell<usize> = const { Cell::new(0) };
    }

    const TEST_PLATFORM: Platform = Platform {
        hide: |_| {},
        quit: |_| FINISHED.with(|finished| finished.set(finished.get() + 1)),
    };

    fn finished() -> usize {
        FINISHED.with(Cell::get)
    }

    #[gpui_kit::test]
    fn quitting_waits_for_the_backend_and_ignores_repeated_requests(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        FINISHED.with(|finished| finished.set(0));
        let (done, shutdown) = tokio::sync::oneshot::channel::<()>();
        cx.update(|cx| quit_after(Some(shutdown), cx, TEST_PLATFORM));
        cx.run_until_parked();
        assert_eq!(finished(), 0, "quit before the backend shut down");
        assert!(cx.update(|cx| cx.has_global::<Quitting>()));

        // A second ⌘Q while the backend shuts down neither quits early nor
        // starts another shutdown.
        let (_, second) = tokio::sync::oneshot::channel::<()>();
        cx.update(|cx| quit_after(Some(second), cx, TEST_PLATFORM));
        cx.run_until_parked();
        assert_eq!(finished(), 0);

        done.send(()).unwrap();
        cx.run_until_parked();
        assert_eq!(finished(), 1);
    }

    #[gpui_kit::test]
    fn quitting_without_a_backend_finishes_at_once(cx: &mut gpui_kit::TestAppContext) {
        FINISHED.with(|finished| finished.set(0));
        cx.update(|cx| quit_after(None::<std::future::Ready<()>>, cx, TEST_PLATFORM));
        assert_eq!(finished(), 1);
        assert!(!cx.update(|cx| cx.has_global::<Quitting>()));
    }
}
