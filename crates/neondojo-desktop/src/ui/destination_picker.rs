pub(crate) use super::radios_by_id as destination_radios;
pub(crate) use super::searchable_select::searchable_select as destination_select;
use gpui_kit::{SharedString, component::searchable_list::SearchableListItem};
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
