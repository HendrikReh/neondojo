//! NeonDojo modal and library dialog wrappers built on `gpui_kit::component::WindowExt`.
//!
//! Enforces NeonDojo's core modal invariants:
//! - Automatic focus save & restore on close (provided by `gpui-kit` `WindowState`)
//! - Stacked dialogs (confirmation over parent modal)
//! - Dynamic `ModalBusyLock`: while busy, Escape, backdrop press, and Close button
//!   are all blocked until the operation finishes
//! - Standardized `LibraryDialog` header (20px semibold title + compact 44×44 Close button)

use crate::i18n::{UiText, current_locale};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::icons::ActionIconName;
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Entity, ParentElement, Styled, Window,
    base::StyledExt,
    component::{WindowExt, dialog::DialogEntrance},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo_i18n::I18n;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Callback invoked when a modal dialog closes.
pub type ModalCloseCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(Debug, Default)]
struct ModalBusyInner {
    busy: Cell<bool>,
    entity: RefCell<Option<Entity<bool>>>,
}

/// Shared handle locking modal dismissal while an async mutation (import,
/// backup restore, delete, analysis start) is in flight.
///
/// Backed by a GPUI [`Entity<bool>`] (attached eagerly via [`Self::new_entity`]
/// or lazily on [`open_modal_dialog`]) so `Root`-owned modal chrome
/// (`modal-close-button`) tracks busy transitions reactively under `gpui-fast`.
#[derive(Debug, Clone, Default)]
pub struct ModalBusyLock(Rc<ModalBusyInner>);

impl ModalBusyLock {
    pub fn new(busy: bool) -> Self {
        Self(Rc::new(ModalBusyInner {
            busy: Cell::new(busy),
            entity: RefCell::new(None),
        }))
    }

    /// Creates a lock already backed by a reactive [`Entity<bool>`].
    pub fn new_entity(busy: bool, cx: &mut App) -> Self {
        let entity = cx.new(|_| busy);
        Self(Rc::new(ModalBusyInner {
            busy: Cell::new(busy),
            entity: RefCell::new(Some(entity)),
        }))
    }

    /// Ensures an [`Entity<bool>`] is attached for reactive `Root` tracking.
    pub(crate) fn ensure_entity(&self, cx: &mut App) -> Entity<bool> {
        let mut slot = self.0.entity.borrow_mut();
        if let Some(entity) = slot.as_ref() {
            entity.clone()
        } else {
            let entity = cx.new(|_| self.0.busy.get());
            *slot = Some(entity.clone());
            entity
        }
    }

    /// Reads busy state while registering the backing [`Entity<bool>`] in the
    /// active render pass's entity-access log.
    pub fn is_busy_cx(&self, cx: &App) -> bool {
        if let Some(entity) = self.0.entity.borrow().as_ref() {
            let _ = *entity.read(cx);
        }
        self.0.busy.get()
    }

    pub fn is_busy(&self) -> bool {
        self.0.busy.get()
    }

    /// Updates busy state and notifies the backing [`Entity<bool>`] on change so
    /// `Root`-owned modal chrome repaints on the next frame without `window.refresh()`.
    pub fn set_busy_cx(&self, busy: bool, cx: &mut App) {
        self.0.busy.set(busy);
        if let Some(entity) = self.0.entity.borrow().clone() {
            entity.update(cx, |state, cx| {
                if *state != busy {
                    *state = busy;
                    cx.notify();
                }
            });
        }
    }

    /// Updates busy state without an [`App`] context. Prefer [`Self::set_busy_cx`]
    /// wherever `&mut App` is available.
    pub fn set_busy(&self, busy: bool) {
        self.0.busy.set(busy);
    }
}

/// Standard modal width presets matching NeonDojo's CSS modal containers.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum ModalSize {
    Compact,
    #[default]
    Standard,
    Wide,
    ExtraWide,
    Custom(f32),
}

impl ModalSize {
    pub const fn width_px(self) -> f32 {
        match self {
            Self::Compact => 420.0,
            Self::Standard => 540.0,
            Self::Wide => 740.0,
            Self::ExtraWide => 940.0,
            Self::Custom(w) => w,
        }
    }
}

/// Configuration for [`open_modal_dialog`] and [`open_library_dialog`].
#[derive(Clone)]
pub struct ModalConfig {
    pub title: UiText,
    pub subtitle: Option<UiText>,
    pub size: ModalSize,
    pub centered: bool,
    pub show_close_button: bool,
    pub overlay_closable: bool,
    pub keyboard_closable: bool,
    pub busy: ModalBusyLock,
    pub palette: Option<NeonPalette>,
    on_request_close: Option<ModalCloseCallback>,
}

impl ModalConfig {
    pub fn new(title: impl Into<UiText>) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            size: ModalSize::Standard,
            centered: true,
            show_close_button: true,
            overlay_closable: true,
            keyboard_closable: true,
            busy: ModalBusyLock::new(false),
            palette: None,
            on_request_close: None,
        }
    }

    pub fn subtitle(mut self, subtitle: impl Into<UiText>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn size(mut self, size: ModalSize) -> Self {
        self.size = size;
        self
    }

    pub fn centered(mut self, centered: bool) -> Self {
        self.centered = centered;
        self
    }

    pub fn show_close_button(mut self, show: bool) -> Self {
        self.show_close_button = show;
        self
    }

    pub fn overlay_closable(mut self, closable: bool) -> Self {
        self.overlay_closable = closable;
        self
    }

    pub fn keyboard_closable(mut self, closable: bool) -> Self {
        self.keyboard_closable = closable;
        self
    }

    pub fn busy_lock(mut self, busy: ModalBusyLock) -> Self {
        self.busy = busy;
        self
    }

    /// Delegate Escape, backdrop and header close to a view with unsaved edits.
    pub fn on_request_close(mut self, callback: ModalCloseCallback) -> Self {
        self.on_request_close = Some(callback);
        self
    }

    pub fn palette(mut self, palette: NeonPalette) -> Self {
        self.palette = Some(palette);
        self
    }
}

/// Opens a NeonDojo modal dialog backed by `gpui-kit`'s stacked dialog manager.
///
/// The `body` and optional `footer` closures follow `WindowExt::open_dialog`'s
/// render-closure contract: create persistent `Entity` state before calling this
/// function and capture handles inside the closures.
pub fn open_modal_dialog<B, F>(
    window: &mut Window,
    cx: &mut App,
    config: ModalConfig,
    body: B,
    footer: Option<F>,
    on_close: Option<ModalCloseCallback>,
) where
    B: Fn(&mut Window, &mut App) -> AnyElement + 'static,
    F: Fn(&mut Window, &mut App) -> AnyElement + 'static,
{
    let body = Rc::new(body);
    let footer = footer.map(Rc::new);
    let busy_entity = config.busy.ensure_entity(cx);

    window.open_dialog(cx, move |mut dialog, window, cx| {
        let palette = config
            .palette
            .unwrap_or_else(|| NeonTheme::current_palette(cx));
        // Reading the backing Entity<bool> registers this Root render closure
        // with gpui-fast's EntityAccessLog so set_busy_cx triggers a repaint.
        let _tracked = *busy_entity.read(cx);
        let is_busy = config.busy.is_busy();
        let busy = config.busy.clone();
        let request_close = config.on_request_close.clone();
        let allow_close = move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
            if busy.is_busy() {
                return false;
            }
            if let Some(request) = &request_close {
                request(event, window, cx);
                return false;
            }
            true
        };
        let close_header = allow_close.clone();
        let confirm = allow_close.clone();

        let header = div()
            .h_flex()
            .items_start()
            .justify_between()
            .gap(px(12.0))
            .pb(px(12.0))
            .border_b_1()
            .border_color(palette.border)
            .child(
                div()
                    .v_flex()
                    .gap(px(4.0))
                    .flex_1()
                    .child(
                        div()
                            .text_dialog()
                            .text_color(palette.text)
                            .child(config.title.resolve(cx)),
                    )
                    .when_some(config.subtitle.as_ref(), |this, subtitle| {
                        this.child(
                            div()
                                .text_meta()
                                .text_color(palette.muted)
                                .child(subtitle.resolve(cx)),
                        )
                    }),
            )
            .when(config.show_close_button, |this| {
                let close_tip = I18n::t(current_locale(cx), "settings", "done");
                this.child(
                    ActionButton::new("modal-close-button")
                        .icon(ActionIconName::Close)
                        .tooltip(close_tip)
                        .shortcut("Escape")
                        .variant(ActionButtonVariant::Ghost)
                        .compact()
                        .palette(palette)
                        .disabled(is_busy)
                        .on_click(move |event, window, cx| {
                            if close_header(event, window, cx) {
                                window.close_dialog(cx);
                            }
                        }),
                )
            });

        let body_el = body(window, cx);
        let footer_el = footer.as_ref().map(|f| f(window, cx));

        dialog = dialog
            .w(px(config.size.width_px()))
            .p(px(20.0))
            .bg(palette.surface)
            .border_1()
            .border_color(palette.border)
            .rounded(px(10.0))
            .close_button(false)
            .entrance(DialogEntrance::None)
            .keyboard(config.keyboard_closable)
            .overlay_closable(config.overlay_closable)
            .on_ok(confirm)
            .on_cancel(allow_close)
            .child(
                div()
                    .v_flex()
                    .gap(px(16.0))
                    .child(header)
                    .child(div().v_flex().gap(px(12.0)).child(body_el)),
            );

        if config.centered {
            dialog = dialog.centered();
        }

        if let Some(footer_content) = footer_el {
            dialog = dialog.footer(
                div()
                    .h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .pt(px(12.0))
                    .border_t_1()
                    .border_color(palette.border)
                    .child(footer_content),
            );
        }

        if let Some(close_cb) = on_close.clone() {
            dialog = dialog.on_close(move |event, window, cx| close_cb(event, window, cx));
        }

        dialog
    });
}

/// Convenience wrapper matching `LibraryDialog.tsx` (standard width, centered,
/// NeonDojo header + footer strip).
pub fn open_library_dialog<B, F>(
    window: &mut Window,
    cx: &mut App,
    title: impl Into<UiText>,
    busy: ModalBusyLock,
    body: B,
    footer: Option<F>,
) where
    B: Fn(&mut Window, &mut App) -> AnyElement + 'static,
    F: Fn(&mut Window, &mut App) -> AnyElement + 'static,
{
    let config = ModalConfig::new(title).busy_lock(busy);
    open_modal_dialog(window, cx, config, body, footer, None);
}
