//! AppKit accepts outer frame limits. GPUI exposes only a content minimum.
use super::{Change, Frame, minimum_content};
use block2::RcBlock;
use gpui_kit::{App, Pixels, Size, Window, px, size};
use objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSApplicationDidChangeScreenParametersNotification, NSView, NSWindow,
    NSWindowDidEnterFullScreenNotification, NSWindowDidExitFullScreenNotification,
    NSWindowStyleMask,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSObjectProtocol, NSPoint, NSRect, NSSize,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::Cell, ptr::NonNull, rc::Rc};

fn ns_size(s: Size<Pixels>) -> NSSize {
    NSSize::new(f32::from(s.width).into(), f32::from(s.height).into())
}

pub(super) fn minimum_frame() -> Option<Size<Pixels>> {
    let frame = NSWindow::frameRectForContentRect_styleMask(
        NSRect::new(NSPoint::ZERO, ns_size(minimum_content())),
        NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Resizable
            | NSWindowStyleMask::Miniaturizable,
        MainThreadMarker::new()?,
    );
    Some(size(
        px(frame.size.width as f32),
        px(frame.size.height as f32),
    ))
}

fn native(window: &Window) -> Option<Retained<NSWindow>> {
    MainThreadMarker::new()?;
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
        return None;
    };
    // SAFETY: GPUI lends its NSView for the lifetime of the handle. Only access it
    // on the main thread and retain the owning NSWindow before returning.
    unsafe { raw.ns_view.cast::<NSView>().as_ref() }.window()
}

pub(super) fn enforce(
    window: &Window,
    maximum: Size<Pixels>,
    target: Option<Frame>,
    move_to_primary: bool,
    changing: Rc<Cell<bool>>,
    cx: &App,
) {
    let Some(native) = native(window) else { return };
    let maximum = ns_size(maximum);
    if target.is_none() && native.maxSize() == maximum {
        return;
    }
    // setFrame synchronously calls GPUI's move and resize handlers. Run it outside
    // the current App borrow, and ignore intermediate frames during the change.
    cx.foreground_executor()
        .spawn(async move {
            if changing.get() || native.styleMask().contains(NSWindowStyleMask::FullScreen) {
                return;
            }
            changing.set(true);
            native.setMaxSize(maximum);
            if let Some(target) = target {
                set_frame(&native, target, move_to_primary);
            }
            changing.set(false);
        })
        .detach();
}

fn set_frame(native: &NSWindow, target: Frame, move_to_primary: bool) {
    let screen = if move_to_primary {
        MainThreadMarker::new().and_then(|mtm| objc2_app_kit::NSScreen::screens(mtm).firstObject())
    } else {
        native.screen()
    };
    let Some(screen) = screen else { return };
    let screen = screen.frame();
    let rect = NSRect::new(
        NSPoint::new(
            screen.origin.x + f64::from(f32::from(target.origin.x)),
            screen.origin.y + screen.size.height - f64::from(f32::from(target.bottom())),
        ),
        ns_size(target.size),
    );
    if native.frame() != rect {
        native.setFrame_display(rect, true);
    }
}

pub(super) struct Observers(Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>);

impl Drop for Observers {
    fn drop(&mut self) {
        for token in &self.0 {
            // SAFETY: these are the tokens registered with this center below.
            unsafe { NSNotificationCenter::defaultCenter().removeObserver((**token).as_ref()) };
        }
    }
}

pub(super) fn observe_window(window: &Window, changing: Rc<Cell<bool>>, cx: &App) -> Observers {
    let mut observers = Observers(Vec::new());
    let Some(native) = native(window) else {
        return observers;
    };
    // Keep fullscreen independent from the maximum for ordinary windows.
    native.setMaxFullScreenContentSize(native.contentMaxSize());
    let handle = window.window_handle();
    // SAFETY: these names are process-lifetime AppKit constants.
    let events = unsafe {
        [
            (NSWindowDidEnterFullScreenNotification, None),
            (
                NSWindowDidExitFullScreenNotification,
                Some(Change::ExitFullscreen),
            ),
            (
                NSApplicationDidChangeScreenParametersNotification,
                Some(Change::Display),
            ),
        ]
    };
    for (event, change) in events {
        let changing = changing.clone();
        let executor = cx.foreground_executor().clone();
        let app = cx.to_async();
        let callback = RcBlock::new(move |_: NonNull<NSNotification>| {
            // GPUI detects fullscreen during entry. Guard intermediate exit
            // frames only once entry has succeeded, since entry can be canceled.
            let Some(change) = change else {
                changing.set(true);
                return;
            };
            let mut app = app.clone();
            let changing = changing.clone();
            executor
                .spawn(async move {
                    if change == Change::ExitFullscreen {
                        changing.set(false);
                    }
                    let _ = handle.update(&mut app, |_, window, cx| {
                        super::sync(window, change, cx);
                        window.refresh();
                    });
                })
                .detach();
        });
        // SAFETY: these window and app notifications run on the main thread.
        // The shell owns and removes the tokens.
        observers.0.push(unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(event),
                if change == Some(Change::Display) {
                    None
                } else {
                    Some(&native)
                },
                None,
                &callback,
            )
        });
    }
    observers
}
