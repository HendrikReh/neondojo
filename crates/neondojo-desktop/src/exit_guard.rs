//! Asks a window's view before the app quits or the window closes, so the user
//! confirms closing NeonDojo and unsaved edits get a Save / Don't Save / Cancel
//! prompt instead of being dropped.
//!
//! ⌘Q, the Quit and Close Window menu items, ⌘W, the window's close button,
//! Dock "Quit" and macOS logout/restart all end up here. On macOS we attach
//! `applicationShouldTerminate:` to GPUI's `NSApplicationDelegate` so external
//! termination requests use `NSTerminateLater`, run the same confirmation and
//! 5-second graceful backend shutdown, and finish via
//! `replyToApplicationShouldTerminate:`.
use crate::app_context::{DesktopAppContext, shutdown_core_runtime};
use crate::i18n::{UiText, current_locale};
use crate::local_state::LocalUiState;
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::tokio_bridge::TokioBridge;
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::icons::{ActionIconName, brand_logo};
use crate::ui::modal::{ModalConfig, ModalSize, dialog_card, open_modal_dialog};
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, BorrowAppContext, Global, InteractiveElement, IntoElement,
    ParentElement, StatefulInteractiveElement, Styled, TestSupportExt, Window, base::StyledExt,
    component::WindowExt, div, prelude::FluentBuilder, px,
};
use neondojo_i18n::{I18n, Param};
use std::{
    cell::RefCell,
    future::Future,
    rc::Rc,
    sync::atomic::{AtomicU8, Ordering},
    time::Instant,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExitIntent {
    Quit,
    CloseWindow,
}

/// Coordinates macOS `applicationShouldTerminate:` with NeonDojo's async exit
/// confirmation and graceful backend shutdown.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TerminationState {
    /// No AppKit `NSTerminateLater` reply is pending.
    Idle = 0,
    /// `applicationShouldTerminate:` returned `NSTerminateLater`; AppKit is
    /// waiting for `replyToApplicationShouldTerminate:`.
    PendingReply = 1,
    /// `exit_guard::quit` finished shutting down and called `App::quit`; the
    /// resulting `applicationShouldTerminate:` must return `NSTerminateNow`.
    AllowImmediate = 2,
}

static TERMINATION_STATE: AtomicU8 = AtomicU8::new(TerminationState::Idle as u8);

fn take_pending_reply() -> bool {
    TERMINATION_STATE
        .compare_exchange(
            TerminationState::PendingReply as u8,
            TerminationState::Idle as u8,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_ok()
}

/// Installs the macOS `applicationShouldTerminate:` delegate method so Dock
/// "Quit", AppleEvent quits, and macOS logout/restart route through this guard.
/// No-op in headless tests and on non-macOS targets.
pub(crate) fn install_macos_termination_hook(cx: &mut App) {
    #[cfg(target_os = "macos")]
    macos::install(cx);
    #[cfg(not(target_os = "macos"))]
    let _ = cx;
}

/// Cancels any pending macOS `NSTerminateLater` request when a quit prompt is
/// cancelled or blocked.
pub(crate) fn cancel_quit() {
    cancel_quit_with(PLATFORM);
}

fn cancel_quit_with(platform: Platform) {
    if take_pending_reply() {
        (platform.reply_to_termination)(false);
    }
}

/// Returns `false` to keep the window open. The guard then owns the follow-up,
/// such as a prompt that later calls [`finish`] or [`cancel_quit`].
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
    reply_to_termination: fn(bool),
}

fn platform_quit(cx: &App) {
    #[cfg(target_os = "macos")]
    TERMINATION_STATE.store(TerminationState::AllowImmediate as u8, Ordering::Release);
    cx.quit();
}

fn platform_reply_to_termination(should_terminate: bool) {
    #[cfg(target_os = "macos")]
    macos::reply(should_terminate);
    #[cfg(not(target_os = "macos"))]
    let _ = should_terminate;
}

const PLATFORM: Platform = Platform {
    hide: App::hide,
    quit: platform_quit,
    reply_to_termination: platform_reply_to_termination,
};

fn complete_platform_quit(cx: &App, platform: Platform) {
    if take_pending_reply() {
        (platform.reply_to_termination)(true);
    } else {
        (platform.quit)(cx);
    }
}

fn quit_after<F>(shutdown: Option<F>, cx: &mut App, platform: Platform)
where
    F: Future + 'static,
{
    if cx.has_global::<Quitting>() {
        return;
    }
    LocalUiState::flush_pending_saves();
    let Some(shutdown) = shutdown else {
        complete_platform_quit(cx, platform);
        return;
    };
    cx.set_global(Quitting);
    (platform.hide)(cx);
    cx.spawn(async move |cx| {
        shutdown.await;
        cx.update(|cx| complete_platform_quit(cx, platform));
    })
    .detach();
}

/// Handles a macOS `applicationShouldTerminate:` request on GPUI's main
/// executor after returning `NSTerminateLater`.
fn handle_system_terminate(cx: &mut App) {
    if cx.has_global::<Quitting>() {
        // Backend shutdown is already running; its completion will send the
        // pending termination reply.
        return;
    }
    if !cx.windows().is_empty() {
        cx.activate(true);
    }
    if may_quit(cx) {
        quit(cx);
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{TERMINATION_STATE, TerminationState, handle_system_terminate};
    use dispatch2::MainThreadBound;
    use gpui_kit::{App, AsyncApp, ForegroundExecutor};
    use objc2::runtime::{AnyObject, Imp, Sel};
    use objc2::{MainThreadMarker, sel};
    use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
    use std::ffi::CStr;
    use std::sync::atomic::Ordering;
    use std::sync::{Mutex, OnceLock};

    struct HookContext {
        executor: ForegroundExecutor,
        app: AsyncApp,
    }

    /// GPUI's handles belong to the main thread, which `MainThreadBound` enforces.
    static HOOK_CONTEXT: OnceLock<Mutex<Option<MainThreadBound<HookContext>>>> = OnceLock::new();

    pub(super) fn install(cx: &mut App) {
        if cx.is_test() {
            return;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let slot = HOOK_CONTEXT.get_or_init(|| Mutex::new(None));
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(MainThreadBound::new(
            HookContext {
                executor: cx.foreground_executor().clone(),
                app: cx.to_async(),
            },
            mtm,
        ));

        let app = NSApplication::sharedApplication(mtm);
        let Some(delegate) = app.delegate() else {
            tracing::warn!(
                "NSApplication delegate unavailable; skipping applicationShouldTerminate: hook"
            );
            return;
        };

        let selector = sel!(applicationShouldTerminate:);
        let delegate: &AnyObject = (*delegate).as_ref();
        let cls = delegate.class();
        if cls.instance_method(selector).is_some() {
            return;
        }

        // Objective-C type encoding for:
        // -(NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)sender
        // On 64-bit macOS, NSApplicationTerminateReply (NSUInteger) is `Q` (unsigned long).
        const TYPES: &CStr = c"Q@:@";
        // SAFETY: both are C function pointers of the same size. The runtime only
        // calls `imp` through `selector`, whose signature the function matches.
        let imp: Imp = unsafe {
            std::mem::transmute::<
                unsafe extern "C" fn(&AnyObject, Sel, &AnyObject) -> NSApplicationTerminateReply,
                Imp,
            >(application_should_terminate)
        };
        // SAFETY: `cls` is GPUI's registered delegate class, which the runtime
        // lets us extend at any time. `TYPES` is NUL-terminated and describes `imp`.
        let added = unsafe {
            objc2::ffi::class_addMethod(
                std::ptr::from_ref(cls).cast_mut(),
                selector,
                imp,
                TYPES.as_ptr(),
            )
        };
        if !added.as_bool() {
            tracing::warn!("Failed to attach applicationShouldTerminate: to NSApplicationDelegate");
        }
    }

    pub(super) fn reply(should_terminate: bool) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        NSApplication::sharedApplication(mtm).replyToApplicationShouldTerminate(should_terminate);
    }

    unsafe extern "C" fn application_should_terminate(
        _this: &AnyObject,
        _sel: Sel,
        _sender: &AnyObject,
    ) -> NSApplicationTerminateReply {
        // If `exit_guard::quit` already confirmed and finished shutting down,
        // let AppKit terminate immediately.
        if TERMINATION_STATE
            .compare_exchange(
                TerminationState::AllowImmediate as u8,
                TerminationState::Idle as u8,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
        {
            return NSApplicationTerminateReply::TerminateNow;
        }

        // Already waiting for an in-flight termination reply.
        if TERMINATION_STATE.load(Ordering::Acquire) == TerminationState::PendingReply as u8 {
            return NSApplicationTerminateReply::TerminateLater;
        }

        let Some(ctx) = MainThreadMarker::new()
            .zip(HOOK_CONTEXT.get())
            .and_then(|(mtm, slot)| {
                slot.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_ref()
                    .map(|hook| {
                        let hook = hook.get(mtm);
                        (hook.executor.clone(), hook.app.clone())
                    })
            })
        else {
            return NSApplicationTerminateReply::TerminateNow;
        };

        TERMINATION_STATE.store(TerminationState::PendingReply as u8, Ordering::Release);
        let (executor, async_app) = ctx;
        executor
            .spawn(async move {
                let mut ran = false;
                async_app.update(|cx| {
                    ran = true;
                    handle_system_terminate(cx);
                });
                if !ran && super::take_pending_reply() {
                    reply(true);
                }
            })
            .detach();
        NSApplicationTerminateReply::TerminateLater
    }
}

/// One-shot bridge from a NeonDojo modal dialog's button/dismiss callbacks to
/// an async exit-guard workflow. First answer wins; closing via Escape,
/// backdrop, or header close falls back cleanly to the cancel choice.
struct ModalReply<T>(Rc<RefCell<Option<tokio::sync::oneshot::Sender<T>>>>);

impl<T> Clone for ModalReply<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T> ModalReply<T> {
    fn channel() -> (Self, tokio::sync::oneshot::Receiver<T>) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        (Self(Rc::new(RefCell::new(Some(tx)))), rx)
    }

    fn send(&self, value: T) {
        if let Some(tx) = self.0.borrow_mut().take() {
            let _ = tx.send(value);
        }
    }
}

fn exit_brand_tile(p: NeonPalette) -> gpui_kit::Div {
    div()
        .size(px(44.0))
        .flex_shrink_0()
        .h_flex()
        .items_center()
        .justify_center()
        .rounded(px(10.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .child(brand_logo(30.0))
}

/// Prompts the user to confirm quitting NeonDojo or closing the window with a
/// NeonDojo-styled modal dialog. Resolves to `true` when the user confirms.
pub(crate) fn prompt_confirm(
    intent: ExitIntent,
    active_jobs: usize,
    window: &mut Window,
    cx: &mut App,
) -> impl Future<Output = bool> + use<> {
    let (reply, rx) = ModalReply::channel();
    let (title_key, detail_key, confirm_key) = match intent {
        ExitIntent::Quit => ("exit.quitTitle", "exit.quitDetail", "exit.confirmQuit"),
        ExitIntent::CloseWindow => ("exit.closeTitle", "exit.closeDetail", "exit.confirmClose"),
    };
    let show_active_jobs = intent == ExitIntent::Quit && active_jobs > 0;

    let reply_on_confirm = reply.clone();
    let reply_on_close = reply.clone();
    let reply_cancel = reply.clone();
    let reply_accept = reply;

    let config = ModalConfig::new(UiText::localized("app", title_key))
        .size(ModalSize::Custom(460.0))
        .on_confirm(Rc::new(move |_, _, _| {
            reply_on_confirm.send(true);
            true
        }));

    open_modal_dialog(
        window,
        cx,
        config,
        move |_: &mut Window, cx: &mut App| -> AnyElement {
            let locale = current_locale(cx);
            let p = NeonTheme::current_palette(cx);
            let detail = I18n::t(locale, "app", detail_key);
            let active_jobs_detail = show_active_jobs.then(|| {
                I18n::format(
                    locale,
                    "app",
                    "exit.quitDetailActiveJobs",
                    &[("count", Param::from(active_jobs as i64))],
                )
            });

            div()
                .id("exit-confirm-dialog-body")
                .test_support()
                .v_flex()
                .gap(px(12.0))
                .child(
                    dialog_card(p).p(px(14.0)).child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(14.0))
                            .child(exit_brand_tile(p))
                            .child(
                                div()
                                    .id("exit-confirm-message")
                                    .test_support()
                                    .aria_label(detail)
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_body()
                                    .text_color(p.text)
                                    .child(detail),
                            ),
                    ),
                )
                .when_some(active_jobs_detail, |this, warning| {
                    this.child(
                        StatusBanner::new("exit-confirm-active-jobs", BannerKind::Warning, warning)
                            .palette(p),
                    )
                })
                .into_any_element()
        },
        Some(move |_: &mut Window, cx: &mut App| -> AnyElement {
            let locale = current_locale(cx);
            let p = NeonTheme::current_palette(cx);
            let cancel_reply = reply_cancel.clone();
            let accept_reply = reply_accept.clone();

            div()
                .h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(
                    ActionButton::new("exit-confirm-cancel")
                        .label(I18n::t(locale, "app", "exit.cancel"))
                        .shortcut("Escape")
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            cancel_reply.send(false);
                            window.close_dialog(cx);
                        }),
                )
                .child(
                    ActionButton::new("exit-confirm-accept")
                        .icon(ActionIconName::Close)
                        .label(I18n::t(locale, "app", confirm_key))
                        .shortcut("Enter")
                        .primary()
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            accept_reply.send(true);
                            window.close_dialog(cx);
                        }),
                )
                .into_any_element()
        }),
        Some(Rc::new(move |_, _, _| {
            reply_on_close.send(false);
        })),
    );

    async move { rx.await.unwrap_or(false) }
}

/// User choice in the unsaved Analysis notes exit/library-switch modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnsavedNotesChoice {
    Save,
    Discard,
    Cancel,
}

/// Prompts whether to save, discard, or cancel before dropping unsaved notes.
pub(crate) fn prompt_unsaved_notes(
    title_key: &'static str,
    detail_key: &'static str,
    count: usize,
    window: &mut Window,
    cx: &mut App,
) -> impl Future<Output = UnsavedNotesChoice> + use<> {
    let (reply, rx) = ModalReply::channel();
    let reply_on_confirm = reply.clone();
    let reply_on_close = reply.clone();
    let reply_cancel = reply.clone();
    let reply_discard = reply.clone();
    let reply_save = reply;

    let config = ModalConfig::new(UiText::localized("annotation", title_key))
        .size(ModalSize::Custom(560.0))
        .on_confirm(Rc::new(move |_, _, _| {
            reply_on_confirm.send(UnsavedNotesChoice::Save);
            true
        }));

    open_modal_dialog(
        window,
        cx,
        config,
        move |_: &mut Window, cx: &mut App| -> AnyElement {
            let locale = current_locale(cx);
            let p = NeonTheme::current_palette(cx);
            let detail = I18n::format(
                locale,
                "annotation",
                detail_key,
                &[("count", Param::from(count as i64))],
            );
            div()
                .id("exit-unsaved-notes-body")
                .test_support()
                .v_flex()
                .gap(px(12.0))
                .child(
                    StatusBanner::new("exit-unsaved-notes-banner", BannerKind::Warning, detail)
                        .palette(p),
                )
                .into_any_element()
        },
        Some(move |_: &mut Window, cx: &mut App| -> AnyElement {
            let locale = current_locale(cx);
            let p = NeonTheme::current_palette(cx);
            let cancel_reply = reply_cancel.clone();
            let discard_reply = reply_discard.clone();
            let save_reply = reply_save.clone();

            div()
                .h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(
                    ActionButton::new("exit-unsaved-notes-cancel")
                        .label(I18n::t(locale, "annotation", "exitCancel"))
                        .variant(ActionButtonVariant::Ghost)
                        .shortcut("Escape")
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            cancel_reply.send(UnsavedNotesChoice::Cancel);
                            window.close_dialog(cx);
                        }),
                )
                .child(
                    ActionButton::new("exit-unsaved-notes-discard")
                        .icon(ActionIconName::Reset)
                        .label(I18n::t(locale, "annotation", "exitDiscard"))
                        .danger()
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            discard_reply.send(UnsavedNotesChoice::Discard);
                            window.close_dialog(cx);
                        }),
                )
                .child(
                    ActionButton::new("exit-unsaved-notes-save")
                        .icon(ActionIconName::Save)
                        .label(I18n::t(locale, "annotation", "exitSave"))
                        .primary()
                        .shortcut("Enter")
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            save_reply.send(UnsavedNotesChoice::Save);
                            window.close_dialog(cx);
                        }),
                )
                .into_any_element()
        }),
        Some(Rc::new(move |_, _, _| {
            reply_on_close.send(UnsavedNotesChoice::Cancel);
        })),
    );

    async move { rx.await.unwrap_or(UnsavedNotesChoice::Cancel) }
}

/// Follow-up modal when saving unsaved notes fails during exit or library
/// change. Resolves to `true` only when the user chooses to discard and proceed.
pub(crate) fn prompt_unsaved_notes_save_failed(
    discard_after_failure_key: &'static str,
    unsaved_count: usize,
    window: &mut Window,
    cx: &mut App,
) -> impl Future<Output = bool> + use<> {
    let (reply, rx) = ModalReply::channel();
    let reply_on_confirm = reply.clone();
    let reply_on_close = reply.clone();
    let reply_discard = reply.clone();
    let reply_keep = reply;

    let config = ModalConfig::new(UiText::localized("annotation", "exitSaveFailedTitle"))
        .size(ModalSize::Custom(540.0))
        .on_confirm(Rc::new(move |_, _, _| {
            reply_on_confirm.send(false);
            true
        }));

    open_modal_dialog(
        window,
        cx,
        config,
        move |_: &mut Window, cx: &mut App| -> AnyElement {
            let locale = current_locale(cx);
            let p = NeonTheme::current_palette(cx);
            let detail = I18n::format(
                locale,
                "annotation",
                "exitSaveFailedDetail",
                &[("count", Param::from(unsaved_count as i64))],
            );
            div()
                .id("exit-save-failed-body")
                .test_support()
                .v_flex()
                .gap(px(12.0))
                .child(
                    StatusBanner::new("exit-save-failed-banner", BannerKind::Error, detail)
                        .palette(p),
                )
                .into_any_element()
        },
        Some(move |_: &mut Window, cx: &mut App| -> AnyElement {
            let locale = current_locale(cx);
            let p = NeonTheme::current_palette(cx);
            let discard_reply = reply_discard.clone();
            let keep_reply = reply_keep.clone();

            div()
                .h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(
                    ActionButton::new("exit-save-failed-discard")
                        .icon(ActionIconName::Reset)
                        .label(I18n::t(locale, "annotation", discard_after_failure_key))
                        .danger()
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            discard_reply.send(true);
                            window.close_dialog(cx);
                        }),
                )
                .child(
                    ActionButton::new("exit-save-failed-keep-editing")
                        .icon(ActionIconName::Edit)
                        .label(I18n::t(locale, "annotation", "exitKeepEditing"))
                        .primary()
                        .shortcut("Enter")
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            keep_reply.send(false);
                            window.close_dialog(cx);
                        }),
                )
                .into_any_element()
        }),
        Some(Rc::new(move |_, _, _| {
            reply_on_close.send(false);
        })),
    );

    async move { rx.await.unwrap_or(false) }
}

/// User choice when leaving NeonDojo with recovered note drafts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecoveredNotesChoice {
    Copy,
    Discard,
    Cancel,
}

/// Prompts whether to copy recovered notes before leaving NeonDojo.
pub(crate) fn prompt_recovered_notes(
    window: &mut Window,
    cx: &mut App,
) -> impl Future<Output = RecoveredNotesChoice> + use<> {
    let (reply, rx) = ModalReply::channel();
    let reply_on_confirm = reply.clone();
    let reply_on_close = reply.clone();
    let reply_cancel = reply.clone();
    let reply_discard = reply.clone();
    let reply_copy = reply;

    let config = ModalConfig::new(UiText::localized("annotation", "exitRecoveredTitle"))
        .size(ModalSize::Custom(620.0))
        .on_confirm(Rc::new(move |_, _, _| {
            reply_on_confirm.send(RecoveredNotesChoice::Copy);
            true
        }));

    open_modal_dialog(
        window,
        cx,
        config,
        move |_: &mut Window, cx: &mut App| -> AnyElement {
            let locale = current_locale(cx);
            let p = NeonTheme::current_palette(cx);
            div()
                .id("exit-recovered-notes-body")
                .test_support()
                .v_flex()
                .gap(px(12.0))
                .child(
                    StatusBanner::new(
                        "exit-recovered-notes-banner",
                        BannerKind::Warning,
                        I18n::t(locale, "annotation", "recoveredNotes"),
                    )
                    .palette(p),
                )
                .into_any_element()
        },
        Some(move |_: &mut Window, cx: &mut App| -> AnyElement {
            let locale = current_locale(cx);
            let p = NeonTheme::current_palette(cx);
            let cancel_reply = reply_cancel.clone();
            let discard_reply = reply_discard.clone();
            let copy_reply = reply_copy.clone();

            div()
                .h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(
                    ActionButton::new("exit-recovered-notes-cancel")
                        .label(I18n::t(locale, "annotation", "exitCancel"))
                        .variant(ActionButtonVariant::Ghost)
                        .shortcut("Escape")
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            cancel_reply.send(RecoveredNotesChoice::Cancel);
                            window.close_dialog(cx);
                        }),
                )
                .child(
                    ActionButton::new("exit-recovered-notes-discard")
                        .icon(ActionIconName::Reset)
                        .label(I18n::t(locale, "annotation", "exitDiscard"))
                        .danger()
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            discard_reply.send(RecoveredNotesChoice::Discard);
                            window.close_dialog(cx);
                        }),
                )
                .child(
                    ActionButton::new("exit-recovered-notes-copy")
                        .icon(ActionIconName::Copy)
                        .label(I18n::t(locale, "annotation", "copyRecoveredNotes"))
                        .primary()
                        .shortcut("Enter")
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            copy_reply.send(RecoveredNotesChoice::Copy);
                            window.close_dialog(cx);
                        }),
                )
                .into_any_element()
        }),
        Some(Rc::new(move |_, _, _| {
            reply_on_close.send(RecoveredNotesChoice::Cancel);
        })),
    );

    async move { rx.await.unwrap_or(RecoveredNotesChoice::Cancel) }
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
    use std::cell::{Cell, RefCell};
    use std::sync::Mutex;

    static STATE_TEST_LOCK: Mutex<()> = Mutex::new(());

    thread_local! {
        static FINISHED: Cell<usize> = const { Cell::new(0) };
        static REPLIES: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    }

    const TEST_PLATFORM: Platform = Platform {
        hide: |_| {},
        quit: |_| FINISHED.with(|finished| finished.set(finished.get() + 1)),
        reply_to_termination: |allow| REPLIES.with(|replies| replies.borrow_mut().push(allow)),
    };

    fn reset_test_counters() {
        TERMINATION_STATE.store(TerminationState::Idle as u8, Ordering::SeqCst);
        FINISHED.with(|finished| finished.set(0));
        REPLIES.with(|replies| replies.borrow_mut().clear());
    }

    fn finished() -> usize {
        FINISHED.with(Cell::get)
    }

    fn replies() -> Vec<bool> {
        REPLIES.with(|replies| replies.borrow().clone())
    }

    #[gpui_kit::test]
    fn quitting_waits_for_the_backend_and_ignores_repeated_requests(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_test_counters();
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
        assert!(replies().is_empty());
    }

    #[gpui_kit::test]
    fn quitting_without_a_backend_finishes_at_once(cx: &mut gpui_kit::TestAppContext) {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_test_counters();
        cx.update(|cx| quit_after(None::<std::future::Ready<()>>, cx, TEST_PLATFORM));
        assert_eq!(finished(), 1);
        assert!(replies().is_empty());
        assert!(!cx.update(|cx| cx.has_global::<Quitting>()));
    }

    #[gpui_kit::test]
    fn pending_system_termination_replies_true_after_backend_shutdown(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_test_counters();
        TERMINATION_STATE.store(TerminationState::PendingReply as u8, Ordering::SeqCst);

        let (done, shutdown) = tokio::sync::oneshot::channel::<()>();
        cx.update(|cx| quit_after(Some(shutdown), cx, TEST_PLATFORM));
        cx.run_until_parked();
        assert_eq!(finished(), 0);
        assert!(replies().is_empty(), "replied before backend shut down");

        done.send(()).unwrap();
        cx.run_until_parked();
        assert_eq!(finished(), 0, "should reply instead of calling App::quit");
        assert_eq!(replies(), vec![true]);
        assert_eq!(
            TERMINATION_STATE.load(Ordering::SeqCst),
            TerminationState::Idle as u8
        );
    }

    #[test]
    fn cancelling_pending_system_termination_replies_false_once() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_test_counters();
        TERMINATION_STATE.store(TerminationState::PendingReply as u8, Ordering::SeqCst);

        cancel_quit_with(TEST_PLATFORM);
        cancel_quit_with(TEST_PLATFORM);
        assert_eq!(replies(), vec![false]);
        assert_eq!(
            TERMINATION_STATE.load(Ordering::SeqCst),
            TerminationState::Idle as u8
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_termination_reply_encoding_matches_hook() {
        use objc2::Encode;
        use objc2_app_kit::NSApplicationTerminateReply;

        assert_eq!(
            NSApplicationTerminateReply::ENCODING,
            usize::ENCODING,
            "class_addMethod type encoding c\"Q@:@\" expects 64-bit unsigned NSUInteger"
        );
        assert_eq!(std::mem::size_of::<NSApplicationTerminateReply>(), 8);
    }
}
