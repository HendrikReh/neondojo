pub(crate) use super::searchable_select::searchable_select as destination_select;
use gpui_kit::{
    Context, SharedString, Styled, Window,
    component::{
        radio::{Radio, RadioGroup},
        searchable_list::SearchableListItem,
    },
};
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

pub(crate) fn destination_radios<V: 'static, R: Into<Radio>>(
    id: &'static str,
    choices: impl IntoIterator<Item = (Uuid, R)>,
    selected: Option<Uuid>,
    on_select: fn(&mut V, Uuid, &mut Window, &mut Context<V>),
    cx: &Context<V>,
) -> RadioGroup {
    let (ids, radios): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
    RadioGroup::horizontal(id)
        .flex_none()
        .max_w_full()
        .selected_index(ids.iter().position(|&id| Some(id) == selected))
        .children(radios)
        .on_change(cx.listener(move |view, &index: &usize, window, cx| {
            on_select(view, ids[index], window, cx);
            cx.notify();
        }))
}
