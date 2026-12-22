use crate::keybindings::{CTX_TEXT_NAV, NavFirst, NavLast, NavNext, NavPrev};
use crate::ui::choice::Choice;
use gpui_kit::{App, InteractiveElement, Window};

/// `index` and `count` refer to enabled radios in their tab order.
pub(crate) fn navigable_radio(
    radio: Choice,
    index: usize,
    count: usize,
    on_select: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
) -> Choice {
    let select = move |target: usize, window: &mut Window, cx: &mut App| {
        // A group disabled while focused keeps its focus handle but loses its tab stops.
        if !window.focused(cx).is_some_and(|handle| handle.tab_stop) {
            return;
        }
        for _ in target..index {
            window.focus_prev(cx);
        }
        for _ in index..target {
            window.focus_next(cx);
        }
        on_select(target, window, cx);
    };
    let prev = select.clone();
    let next = select.clone();
    let first = select.clone();
    radio
        .key_context(CTX_TEXT_NAV)
        .on_action(move |_: &NavPrev, w, cx| prev((index + count - 1) % count, w, cx))
        .on_action(move |_: &NavNext, w, cx| next((index + 1) % count, w, cx))
        .on_action(move |_: &NavFirst, w, cx| first(0, w, cx))
        .on_action(move |_: &NavLast, w, cx| select(count - 1, w, cx))
}
