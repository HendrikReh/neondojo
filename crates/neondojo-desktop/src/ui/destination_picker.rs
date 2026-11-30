use gpui_kit::{
    Context, SharedString, Window,
    component::{
        searchable_list::SearchableListItem,
        select::{SearchableVec, Select, SelectEvent, SelectState},
    },
};
use std::hash::{DefaultHasher, Hash, Hasher};
use uuid::Uuid;

pub(crate) const MAX_ONE_CLICK_DESTINATIONS: usize = 4;

#[derive(Clone, Hash)]
pub(crate) struct Destination {
    pub id: Uuid,
    pub name: SharedString,
}

impl SearchableListItem for Destination {
    type Value = Uuid;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn value(&self) -> &Uuid {
        &self.id
    }
}

pub(crate) fn destination_select<V: 'static>(
    id: &'static str,
    destinations: Vec<Destination>,
    selected: Option<Uuid>,
    on_select: fn(&mut V, Uuid),
    window: &mut Window,
    cx: &mut Context<V>,
) -> Select<SearchableVec<Destination>> {
    // Keep the search across renders, and refresh options when IDs, names or order change.
    let mut hasher = DefaultHasher::new();
    destinations.hash(&mut hasher);
    let owner = cx.weak_entity();
    let state = window.use_keyed_state((id, hasher.finish()), cx, |window, cx| {
        cx.subscribe_self(move |_, event, cx| {
            if let SelectEvent::Confirm(Some(id)) = event {
                let _ = owner.update(cx, |view, cx| {
                    on_select(view, *id);
                    cx.notify();
                });
            }
        })
        .detach();
        SelectState::new(SearchableVec::new(destinations), None, window, cx).searchable(true)
    });
    if state.read(cx).selected_value().copied() != selected {
        state.update(cx, |state, cx| match selected {
            Some(id) => state.set_selected_value(&id, window, cx),
            None => state.set_selected_index(None, window, cx),
        });
    }
    Select::new(&state).id(id)
}
