use super::state::database_display_name;
use gpui_kit::{
    Context, SharedString, Window,
    component::{
        searchable_list::SearchableListItem,
        select::{SearchableVec, Select, SelectEvent, SelectState},
    },
};
use neondojo::databases::Database;
use neondojo_i18n::Locale;
use std::hash::{DefaultHasher, Hash, Hasher};
use uuid::Uuid;

pub(super) const MAX_ONE_CLICK_DESTINATIONS: usize = 4;

#[derive(Clone, Hash)]
pub(super) struct DatabaseDestination {
    id: Uuid,
    name: SharedString,
}

impl SearchableListItem for DatabaseDestination {
    type Value = Uuid;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn value(&self) -> &Uuid {
        &self.id
    }
}

pub(super) fn destination_select<'a, V: 'static>(
    id: &'static str,
    databases: impl IntoIterator<Item = &'a Database>,
    locale: Locale,
    selected: Option<Uuid>,
    on_select: fn(&mut V, Uuid),
    window: &mut Window,
    cx: &mut Context<V>,
) -> Select<SearchableVec<DatabaseDestination>> {
    let destinations: Vec<_> = databases
        .into_iter()
        .map(|db| DatabaseDestination {
            id: db.id,
            name: database_display_name(db, locale).into(),
        })
        .collect();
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
    if let Some(id) = selected
        && state.read(cx).selected_value() != Some(&id)
    {
        state.update(cx, |state, cx| state.set_selected_value(&id, window, cx));
    }
    Select::new(&state).id(id)
}
