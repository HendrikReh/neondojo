//! Turns updates of an entity into the shared callbacks that renderers take.

use gpui_kit::{App, ClickEvent, Context, Entity, Window};
use std::rc::Rc;

/// Zero-argument GPUI UI callback alias.
pub type UiAction = Rc<dyn Fn(&mut Window, &mut App)>;
/// Single-argument GPUI UI callback alias.
pub type UiCallback<A> = Rc<dyn Fn(A, &mut Window, &mut App)>;
/// Two-argument GPUI UI callback alias.
pub type UiCallback2<A, B> = Rc<dyn Fn(A, B, &mut Window, &mut App)>;
/// Three-argument GPUI UI callback alias.
pub type UiCallback3<A, B, C> = Rc<dyn Fn(A, B, C, &mut Window, &mut App)>;
/// Four-argument GPUI UI callback alias.
pub type UiCallback4<A, B, C, D> = Rc<dyn Fn(A, B, C, D, &mut Window, &mut App)>;
/// Five-argument GPUI UI callback alias.
pub type UiCallback5<A, B, C, D, E> = Rc<dyn Fn(A, B, C, D, E, &mut Window, &mut App)>;
/// Mouse click callback alias.
pub type ClickCb = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Each method wraps `run` in a callback that updates the wired entity.
pub(crate) struct Wire<'a, T>(pub &'a Entity<T>);

impl<T: 'static> Wire<'_, T> {
    pub fn action(&self, run: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static) -> UiAction {
        let entity = self.0.clone();
        Rc::new(move |window, cx| entity.update(cx, |t, cx| run(t, window, cx)))
    }

    pub fn click(&self, run: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static) -> ClickCb {
        let entity = self.0.clone();
        Rc::new(move |_, window, cx| entity.update(cx, |t, cx| run(t, window, cx)))
    }

    pub fn call<A: 'static>(
        &self,
        run: impl Fn(&mut T, A, &mut Window, &mut Context<T>) + 'static,
    ) -> UiCallback<A> {
        let entity = self.0.clone();
        Rc::new(move |a, window, cx| entity.update(cx, |t, cx| run(t, a, window, cx)))
    }

    pub fn call2<A: 'static, B: 'static>(
        &self,
        run: impl Fn(&mut T, A, B, &mut Window, &mut Context<T>) + 'static,
    ) -> UiCallback2<A, B> {
        let entity = self.0.clone();
        Rc::new(move |a, b, window, cx| entity.update(cx, |t, cx| run(t, a, b, window, cx)))
    }

    pub fn call3<A: 'static, B: 'static, C: 'static>(
        &self,
        run: impl Fn(&mut T, A, B, C, &mut Window, &mut Context<T>) + 'static,
    ) -> UiCallback3<A, B, C> {
        let entity = self.0.clone();
        Rc::new(move |a, b, c, window, cx| entity.update(cx, |t, cx| run(t, a, b, c, window, cx)))
    }
}
