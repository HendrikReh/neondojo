use crate::i18n::current_locale;
use crate::theme::{NeonTheme, NeonTypographyExt};
use crate::ui::destination_picker::{Destination, MAX_ONE_CLICK_DESTINATIONS, destination_select};
use gpui_kit::{
    Context, IntoElement, ParentElement, Styled, Window, base::StyledExt,
    component::radio::RadioGroup, div, px,
};
use neondojo::learning::Deck;
use neondojo_i18n::{I18n, Param};
use uuid::Uuid;

pub(crate) fn deck_picker<V: 'static>(
    id: &'static str,
    decks: &[Deck],
    selected: Option<Uuid>,
    disabled: bool,
    on_select: fn(&mut V, Uuid, &mut Window, &mut Context<V>),
    window: &mut Window,
    cx: &mut Context<V>,
) -> impl IntoElement + use<V> {
    let locale = current_locale(cx);
    let choices: Vec<_> = decks
        .iter()
        .map(|deck| {
            let count = I18n::format(
                locale,
                "position-browser",
                "deckCount",
                &[("count", Param::from(deck.card_count))],
            );
            Destination {
                id: deck.id,
                name: format!("{} ({count})", deck.name).into(),
            }
        })
        .collect();
    let label = I18n::t(locale, "position-browser", "chooseDeck");
    let picker = if choices.len() > MAX_ONE_CLICK_DESTINATIONS {
        destination_select(id, choices, selected, on_select, window, cx)
            .accessibility_label(label)
            .placeholder(label)
            .search_placeholder(I18n::t(locale, "position-browser", "searchDecks"))
            .disabled(disabled)
            .into_any_element()
    } else {
        let owner = cx.weak_entity();
        RadioGroup::horizontal(id)
            .flex_none()
            .disabled(disabled)
            .selected_index(
                choices
                    .iter()
                    .position(|choice| Some(choice.id) == selected),
            )
            .children(choices.iter().map(|choice| choice.name.clone()))
            .on_change(move |&index, window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    on_select(view, choices[index].id, window, cx);
                    cx.notify();
                });
            })
            .into_any_element()
    };
    div()
        .v_flex()
        .gap(px(6.))
        .child(
            div()
                .text_label()
                .text_color(NeonTheme::current_palette(cx).text)
                .child(label),
        )
        .child(picker)
}
