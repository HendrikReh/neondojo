use gpui_kit::{
    Context, Window,
    component::{
        searchable_list::SearchableListItem,
        select::{SearchableVec, Select, SelectEvent, SelectState},
    },
};
use std::hash::{DefaultHasher, Hash, Hasher};

pub(crate) fn searchable_select<V: 'static, T>(
    id: &'static str,
    choices: Vec<T>,
    selected: Option<T::Value>,
    on_select: impl Fn(&mut V, T::Value, &mut Window, &mut Context<V>) + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Select<SearchableVec<T>>
where
    T: SearchableListItem + Hash + 'static,
    T::Value: 'static,
{
    // Keep the search across renders, and refresh options when IDs, names or order change.
    let mut hasher = DefaultHasher::new();
    cx.entity_id().hash(&mut hasher);
    choices.hash(&mut hasher);
    let owner = cx.weak_entity();
    let state = window.use_keyed_state((id, hasher.finish()), cx, |window, cx| {
        window
            .subscribe(
                &cx.entity(),
                cx,
                move |_, event: &SelectEvent<SearchableVec<T>>, window, cx| {
                    if let SelectEvent::Confirm(Some(id)) = event {
                        let _ = owner.update(cx, |view, cx| {
                            on_select(view, id.clone(), window, cx);
                            cx.notify();
                        });
                    }
                },
            )
            .detach();
        SelectState::new(SearchableVec::new(choices), None, window, cx).searchable(true)
    });
    if state.read(cx).selected_value() != selected.as_ref() {
        state.update(cx, |state, cx| match selected {
            Some(id) => state.set_selected_value(&id, window, cx),
            None => state.set_selected_index(None, window, cx),
        });
    }
    Select::new(&state).id(id)
}
