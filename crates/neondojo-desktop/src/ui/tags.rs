use crate::{
    i18n::{current_locale, format_domain_error, localized_input},
    theme::{NeonTheme, NeonTypographyExt},
    tokio_bridge::TokioBridge,
    ui::{
        action_button::ActionButton,
        banners::{BannerKind, StatusBanner},
        modal::{ModalBusyLock, ModalConfig, open_modal_dialog},
        searchable_select::searchable_select,
    },
};
use gpui_kit::{
    AnyElement, App, AppContext, Context, IntoElement, ParentElement, Render, SharedString, Styled,
    Window,
    base::StyledExt,
    component::{
        WindowExt,
        input::{Input, InputState, Textarea, TextareaState},
        searchable_list::SearchableListItem,
        select::{SearchableVec, Select},
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::{
    annotations::{Annotation, AnnotationKind, AnnotationTag, AnnotationUpdate},
    domain_error::ErrorKind,
    facade::BackendFacade,
};
use neondojo_i18n::{I18n, Param};
use std::rc::Rc;

#[derive(Clone, Hash)]
pub(crate) struct TagOption(String);

impl SearchableListItem for TagOption {
    type Value = String;

    fn title(&self) -> SharedString {
        self.0.clone().into()
    }

    fn value(&self) -> &String {
        &self.0
    }
}

pub(crate) fn tag_picker<V: 'static>(
    id: &'static str,
    names: impl IntoIterator<Item = String>,
    selected: Option<String>,
    on_pick: impl Fn(&mut V, String, &mut Window, &mut Context<V>) + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Select<SearchableVec<TagOption>> {
    let locale = current_locale(cx);
    let choose = I18n::t(locale, "annotation", "chooseTag");
    searchable_select(
        id,
        names.into_iter().map(TagOption).collect(),
        selected,
        on_pick,
        window,
        cx,
    )
    .accessibility_label(choose)
    .placeholder(choose)
    .search_placeholder(I18n::t(locale, "annotation", "searchTags"))
}

pub(crate) fn lowercase_tag(text: &str) -> String {
    text.trim().to_lowercase()
}

pub(crate) fn tag_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(lowercase_tag)
        .filter(|tag| !tag.is_empty())
        .collect()
}

pub(crate) fn append_tag(text: &str, tag: String) -> String {
    let mut tags = tag_lines(text);
    if !tags.contains(&tag) {
        tags.push(tag);
    }
    tags.join("\n")
}

enum CatalogEdit {
    Create(String),
    Rename { old: String, new: String },
    Remove(AnnotationTag),
}

struct TagManager {
    facade: BackendFacade,
    entries: Vec<AnnotationTag>,
    selected: Option<String>,
    name: gpui_kit::Entity<InputState>,
    confirming_removal: bool,
    error: Option<SharedString>,
    busy: ModalBusyLock,
    on_change: Rc<dyn Fn(&mut App)>,
}

pub(crate) fn open_tag_manager(
    facade: BackendFacade,
    on_change: impl Fn(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let title = I18n::t(current_locale(cx), "annotation", "manageTags");
    let busy = ModalBusyLock::new_entity(true, cx);
    let name = localized_input("annotation", "tagName", window, cx);
    let view = cx.new(|cx| {
        let mut view = TagManager {
            facade,
            entries: Vec::new(),
            selected: None,
            name,
            confirming_removal: false,
            error: None,
            busy: busy.clone(),
            on_change: Rc::new(on_change),
        };
        cx.observe(&view.name, |_: &mut TagManager, _, cx| cx.notify())
            .detach();
        view.load(cx);
        view
    });
    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(title).busy_lock(busy),
        move |_, _| view.clone().into_any_element(),
        None::<fn(&mut Window, &mut App) -> AnyElement>,
        None,
    );
}

impl TagManager {
    fn load(&mut self, cx: &mut Context<Self>) {
        self.busy.set_busy_cx(true, cx);
        let facade = self.facade.clone();
        let task = TokioBridge::read(
            cx,
            move || async move { facade.annotation_tag_catalog().await },
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                view.busy.set_busy_cx(false, cx);
                match result {
                    Ok(Ok(entries)) => {
                        if view
                            .selected
                            .as_ref()
                            .is_some_and(|s| !entries.iter().any(|entry| &entry.name == s))
                        {
                            view.selected = None;
                        }
                        view.entries = entries;
                    }
                    Ok(Err(err)) => {
                        view.error = Some(format_domain_error(current_locale(cx), &err).into())
                    }
                    Err(err) => view.error = Some(err.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select(&mut self, name: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |input, cx| {
            input.set_value(name.clone().unwrap_or_default(), window, cx)
        });
        self.selected = name;
        self.confirming_removal = false;
        self.error = None;
        cx.notify();
    }

    fn apply(&mut self, edit: CatalogEdit, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        self.busy.set_busy_cx(true, cx);
        self.confirming_removal = false;
        self.error = None;
        let facade = self.facade.clone();
        let task = TokioBridge::write(cx, move || async move {
            match edit {
                CatalogEdit::Create(name) => facade.create_annotation_tag(name).await.map(Some),
                CatalogEdit::Rename { old, new } => {
                    facade.rename_annotation_tag(old, new).await.map(Some)
                }
                CatalogEdit::Remove(tag) => facade
                    .remove_annotation_tag(tag.name, tag.uses)
                    .await
                    .map(|()| None),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.busy.set_busy_cx(false, cx);
                match result {
                    Ok(Ok(name)) => {
                        view.select(name, window, cx);
                        (view.on_change)(cx);
                        view.load(cx);
                    }
                    Ok(Err(err)) => {
                        view.error = Some(format_domain_error(current_locale(cx), &err).into());
                        if matches!(err.kind, ErrorKind::Conflict | ErrorKind::NotFound) {
                            view.load(cx);
                        }
                    }
                    Err(err) => view.error = Some(err.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for TagManager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let palette = NeonTheme::current_palette(cx);
        let t = |key| I18n::t(locale, "annotation", key);
        let busy = self.busy.is_busy_cx(cx);
        let selected = self
            .entries
            .iter()
            .find(|entry| Some(&entry.name) == self.selected.as_ref())
            .cloned();
        let name = lowercase_tag(&self.name.read(cx).value());
        let unchanged = selected.as_ref().is_some_and(|entry| entry.name == name);
        let choice = tag_picker(
            "tag-manager-picker",
            self.entries.iter().map(|tag| tag.name.clone()),
            selected.as_ref().map(|tag| tag.name.clone()),
            |view, name, window, cx| view.select(Some(name), window, cx),
            window,
            cx,
        );
        let editing = selected.is_some();
        let confirm = self.confirming_removal;
        div()
            .v_flex()
            .gap(px(10.))
            .when_some(self.error.clone(), |el, message| {
                el.child(
                    StatusBanner::new("tag-manager-error", BannerKind::Error, message)
                        .palette(palette),
                )
            })
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(choice.disabled(busy || confirm)),
                    )
                    .child(
                        ActionButton::new("tag-manager-new")
                            .label(t("newTag"))
                            .palette(palette)
                            .disabled(busy || confirm)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.select(None, window, cx);
                                view.name.update(cx, |input, cx| input.focus(window, cx));
                            })),
                    ),
            )
            .when_some(selected.clone(), |el, tag| {
                el.child(
                    div()
                        .text_meta()
                        .text_color(palette.muted)
                        .child(I18n::format(
                            locale,
                            "annotation",
                            "tagUses",
                            &[("count", Param::from(tag.uses))],
                        )),
                )
            })
            .when(!confirm, |el| {
                el.child(
                    Input::new(&self.name)
                        .id("tag-manager-name")
                        .aria_label(t("tagName"))
                        .disabled(busy),
                )
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(
                            ActionButton::new("tag-manager-save")
                                .label(t(if editing { "renameTag" } else { "createTag" }))
                                .palette(palette)
                                .primary()
                                .disabled(busy || name.is_empty() || unchanged)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    let name = lowercase_tag(&view.name.read(cx).value());
                                    if !name.is_empty() {
                                        let edit = match &view.selected {
                                            Some(old) => CatalogEdit::Rename {
                                                old: old.clone(),
                                                new: name,
                                            },
                                            None => CatalogEdit::Create(name),
                                        };
                                        view.apply(edit, window, cx);
                                    }
                                })),
                        )
                        .when(editing, |row| {
                            row.child(
                                ActionButton::new("tag-manager-delete")
                                    .label(t("deleteTag"))
                                    .palette(palette)
                                    .danger()
                                    .disabled(busy)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.confirming_removal = true;
                                        cx.notify();
                                    })),
                            )
                        }),
                )
            })
            .when_some(selected.filter(|_| confirm), |el, tag| {
                el.child(div().text_body().child(I18n::format(
                    locale,
                    "annotation",
                    "confirmDeleteTag",
                    &[
                        ("tag", Param::from(tag.name.as_str())),
                        ("count", Param::from(tag.uses)),
                    ],
                )))
                .child(
                    div()
                        .h_flex()
                        .gap(px(8.))
                        .child(
                            ActionButton::new("tag-manager-keep")
                                .label(I18n::t(locale, "library", "cancel"))
                                .palette(palette)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.confirming_removal = false;
                                    cx.notify();
                                })),
                        )
                        .child(
                            ActionButton::new("tag-manager-confirm-delete")
                                .label(t("deleteTag"))
                                .palette(palette)
                                .danger()
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.apply(CatalogEdit::Remove(tag.clone()), window, cx);
                                })),
                        ),
                )
            })
            .child(
                ActionButton::new("tag-manager-close")
                    .label(I18n::t(locale, "recurring-mistakes", "close"))
                    .palette(palette)
                    .disabled(busy)
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
    }
}

struct PositionTagEditor {
    id: uuid::Uuid,
    annotation: Option<Annotation>,
    field: gpui_kit::Entity<TextareaState>,
    names: Vec<String>,
    facade: BackendFacade,
    busy: ModalBusyLock,
    error: Option<SharedString>,
    on_change: Rc<dyn Fn(&mut App)>,
}

pub(crate) fn open_position_tags(
    id: uuid::Uuid,
    facade: BackendFacade,
    on_change: impl Fn(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let locale = current_locale(cx);
    let busy = ModalBusyLock::new_entity(true, cx);
    let field = cx.new(|cx| {
        TextareaState::new(window, cx).rows(4).placeholder(I18n::t(
            locale,
            "annotation",
            "tagEntryLines",
        ))
    });
    let data = facade.clone();
    let task = TokioBridge::read(cx, move || async move {
        tokio::join!(
            data.get_annotations(AnnotationKind::Position, id),
            data.annotation_tag_names(),
        )
    });
    let view = cx.new(|cx: &mut Context<PositionTagEditor>| {
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.busy.set_busy_cx(false, cx);
                match result {
                    Ok((Ok(annotation), names)) => {
                        view.field.update(cx, |input, cx| {
                            input.set_value(annotation.tags.join("\n"), window, cx)
                        });
                        view.names = names.unwrap_or_default();
                        view.annotation = Some(annotation);
                    }
                    Ok((Err(err), _)) => {
                        view.error = Some(format_domain_error(current_locale(cx), &err).into())
                    }
                    Err(err) => view.error = Some(err.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
        PositionTagEditor {
            id,
            annotation: None,
            field,
            names: Vec::new(),
            facade,
            busy: busy.clone(),
            error: None,
            on_change: Rc::new(on_change),
        }
    });
    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(I18n::t(locale, "annotation", "editPositionTags")).busy_lock(busy),
        move |_, _| view.clone().into_any_element(),
        None::<fn(&mut Window, &mut App) -> AnyElement>,
        None,
    );
}

impl PositionTagEditor {
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(annotation) = &self.annotation else {
            return;
        };
        if self.busy.is_busy_cx(cx) {
            return;
        }
        let update = AnnotationUpdate {
            expected_version: annotation.version,
            comment: annotation.comment.clone(),
            tags: tag_lines(&self.field.read(cx).value()),
        };
        let id = self.id;
        let facade = self.facade.clone();
        let task = TokioBridge::write(cx, move || async move {
            facade
                .save_annotations(AnnotationKind::Position, id, update)
                .await
        });
        self.error = None;
        self.busy.set_busy_cx(true, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.busy.set_busy_cx(false, cx);
                match result {
                    Ok(Ok(_)) => {
                        (view.on_change)(cx);
                        window.close_dialog(cx);
                    }
                    Ok(Err(err)) => {
                        view.error = Some(format_domain_error(current_locale(cx), &err).into())
                    }
                    Err(err) => view.error = Some(err.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for PositionTagEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let label = |key| I18n::t(locale, "annotation", key);
        let busy = self.busy.is_busy_cx(cx);
        let ready = !busy && self.annotation.is_some();
        let picker = tag_picker(
            "saved-position-tag-picker",
            self.names.iter().cloned(),
            None,
            |view, tag, window, cx| {
                view.field.update(cx, |field, cx| {
                    field.set_value(append_tag(&field.value(), tag), window, cx);
                });
            },
            window,
            cx,
        )
        .disabled(!ready);
        div()
            .v_flex()
            .gap(px(8.))
            .when_some(self.error.clone(), |el, error| {
                el.child(
                    StatusBanner::new("position-tag-error", BannerKind::Error, error).palette(p),
                )
            })
            .child(
                div()
                    .text_meta()
                    .text_color(p.muted)
                    .child(label("tagNamesHint")),
            )
            .child(
                Textarea::new(&self.field)
                    .accessibility_id("position-tag-lines")
                    .aria_label(label("tagEntryLines"))
                    .disabled(!ready),
            )
            .child(picker)
            .child(
                div()
                    .h_flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        ActionButton::new("position-tag-cancel")
                            .label(I18n::t(locale, "library", "cancel"))
                            .palette(p)
                            .disabled(busy)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("position-tag-save")
                            .label(I18n::t(locale, "library", "save"))
                            .palette(p)
                            .primary()
                            .disabled(!ready)
                            .on_click(cx.listener(|view, _, window, cx| view.save(window, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_from_the_picker_and_custom_lines_are_lowercase() {
        let tags = append_tag(" Race \nHolding Game\n", "bearoff".into());
        assert_eq!(tag_lines(&tags), ["race", "holding game", "bearoff"]);
        assert_eq!(append_tag(&tags, "race".into()), tags);
    }
}
