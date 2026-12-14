//! Shared player and database scope filters for the native workspaces.

use crate::i18n::current_locale;
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::destination_picker::MAX_ONE_CLICK_DESTINATIONS;
use crate::workspaces::library::state::database_display_name;
use gpui_kit::SharedString;
use gpui_kit::component::radio::RadioGroup;
use gpui_kit::component::searchable_list::SearchableListItem;
use gpui_kit::{
    App, AppContext, Context, Entity, IntoElement, ParentElement, Styled, Window,
    base::StyledExt,
    component::select::{SearchableVec, Select, SelectEvent, SelectState},
    div, px,
};
use neondojo::databases::Database;
use neondojo_i18n::{I18n, Locale};
use std::hash::{DefaultHasher, Hash, Hasher};
use uuid::Uuid;

pub(crate) struct PlayerPicker {
    select: Entity<SelectState<SearchableVec<String>>>,
    players: Vec<String>,
    items_changed: bool,
}

impl PlayerPicker {
    pub(crate) fn new<V: 'static>(
        window: &mut Window,
        cx: &mut Context<V>,
        on_select: fn(&mut V, String, &mut Context<V>),
    ) -> Self {
        let select = cx.new(|cx| {
            SelectState::new(SearchableVec::new(Vec::new()), None, window, cx).searchable(true)
        });
        cx.subscribe(&select, move |workspace, _, event, cx| {
            let SelectEvent::Confirm(player) = event;
            on_select(workspace, player.clone().unwrap_or_default(), cx);
        })
        .detach();
        Self {
            select,
            players: vec![],
            items_changed: false,
        }
    }

    pub(crate) fn set_players(&mut self, players: Vec<String>) {
        if self.players != players {
            self.players = players;
            self.items_changed = true;
        }
    }

    pub(crate) fn available_player<'a>(&self, selected: &'a str) -> &'a str {
        if self.players.iter().any(|name| name == selected) {
            selected
        } else {
            ""
        }
    }

    pub(crate) fn render(
        &mut self,
        id: &'static str,
        selected: &str,
        locale: Locale,
        palette: NeonPalette,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement + use<> {
        self.render_with_placeholder(
            id,
            selected,
            I18n::t(locale, "recurring-mistakes", "choose"),
            locale,
            palette,
            window,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_with_placeholder(
        &mut self,
        id: &'static str,
        selected: &str,
        placeholder: &'static str,
        locale: Locale,
        palette: NeonPalette,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement + use<> {
        if self.items_changed {
            self.select.update(cx, |select, cx| {
                select.set_items(SearchableVec::new(self.players.clone()), window, cx);
            });
            self.items_changed = false;
        }
        if self
            .select
            .read(cx)
            .selected_value()
            .map(String::as_str)
            .unwrap_or("")
            != selected
        {
            self.select.update(cx, |select, cx| {
                select.set_selected_value(&selected.to_owned(), window, cx);
            });
        }
        let label = I18n::t(locale, "recurring-mistakes", "player");
        div()
            .v_flex()
            .gap(px(2.))
            .min_w_0()
            .child(div().text_meta().text_color(palette.muted).child(label))
            .child(
                div().w(px(220.)).max_w_full().h(px(32.)).child(
                    Select::new(&self.select)
                        .id(id)
                        .accessibility_label(label)
                        .placeholder(placeholder)
                        .search_placeholder(I18n::t(locale, "player-directory", "search"))
                        .cleanable(true)
                        .disabled(self.players.is_empty()),
                ),
            )
    }
}

#[derive(Clone)]
struct DatabaseScope {
    id: Option<Uuid>,
    name: SharedString,
}

impl SearchableListItem for DatabaseScope {
    type Value = Option<Uuid>;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.id
    }
}

/// Keep short lists visible in workspaces that offer one-click database filters.
pub(crate) fn database_scope_choices<V: 'static>(
    id: &'static str,
    databases: &[Database],
    selected: Option<Uuid>,
    on_select: fn(&mut V, Option<Uuid>, &mut Context<V>),
    window: &mut Window,
    cx: &mut Context<V>,
) -> impl IntoElement + use<V> {
    if databases.len() > MAX_ONE_CLICK_DESTINATIONS {
        return database_scope_picker(id, databases, selected, on_select, window, cx)
            .into_any_element();
    }

    let locale = current_locale(cx);
    let all = I18n::t(locale, "recurring-mistakes", "allDatabases");
    let ids: Vec<_> = std::iter::once(None)
        .chain(databases.iter().map(|db| Some(db.id)))
        .collect();
    RadioGroup::horizontal(id)
        .flex_none()
        .selected_index(ids.iter().position(|&id| id == selected))
        .child(all)
        .children(databases.iter().map(|db| database_display_name(db, locale)))
        .on_change(cx.listener(move |view, &index, _, cx| on_select(view, ids[index], cx)))
        .into_any_element()
}

pub(crate) fn database_scope_picker<V: 'static>(
    id: &'static str,
    databases: &[Database],
    selected: Option<Uuid>,
    on_select: fn(&mut V, Option<Uuid>, &mut Context<V>),
    window: &mut Window,
    cx: &mut Context<V>,
) -> impl IntoElement + use<V> {
    let locale = current_locale(cx);
    let label = I18n::t(locale, "recurring-mistakes", "database");
    let all = I18n::t(locale, "recurring-mistakes", "allDatabases");
    let mut key = DefaultHasher::new();
    all.hash(&mut key);
    for db in databases {
        db.id.hash(&mut key);
        db.name.hash(&mut key);
    }
    let owner = cx.weak_entity();
    let state = window.use_keyed_state((id, key.finish()), cx, |window, cx| {
        cx.subscribe_self(move |_, event, cx| {
            if let SelectEvent::Confirm(Some(id)) = event {
                let _ = owner.update(cx, |v, cx| on_select(v, *id, cx));
            }
        })
        .detach();
        let options: Vec<DatabaseScope> = std::iter::once(DatabaseScope {
            id: None,
            name: all.into(),
        })
        .chain(databases.iter().map(|db| DatabaseScope {
            id: Some(db.id),
            name: database_display_name(db, locale).into(),
        }))
        .collect();
        SelectState::new(SearchableVec::new(options), None, window, cx).searchable(true)
    });
    let missing = selected.is_some_and(|id| !databases.iter().any(|db| db.id == id));
    let available = (!missing).then_some(selected);
    if state.read(cx).selected_value().copied() != available {
        state.update(cx, |state, cx| match available {
            Some(scope) => state.set_selected_value(&scope, window, cx),
            None => state.set_selected_index(None, window, cx),
        });
    }
    let palette = NeonTheme::current_palette(cx);
    div()
        .v_flex()
        .gap(px(4.))
        .child(div().text_label().text_color(palette.muted).child(label))
        .child(
            div().w(px(275.)).max_w_full().h(px(32.)).child(
                Select::new(&state)
                    .id(id)
                    .accessibility_label(label)
                    .placeholder(if missing {
                        I18n::t(locale, "position-browser", "missing")
                    } else {
                        all
                    })
                    .search_placeholder(I18n::t(locale, "recurring-mistakes", "searchDatabases")),
            ),
        )
}

#[cfg(test)]
pub(super) fn test_database(name: &str) -> Database {
    let now = chrono::Utc::now();
    Database {
        id: Uuid::new_v4(),
        name: name.into(),
        description: String::new(),
        version: 1,
        is_default: false,
        is_system: false,
        created_at: now,
        updated_at: now,
        match_count: 0,
        analyzed_count: 0,
        eligible_count: 0,
    }
}
