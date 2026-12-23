use crate::{
    i18n::{current_locale, localized_input},
    theme::{NeonTheme, NeonTypographyExt},
    tokio_bridge::TokioBridge,
    ui::{
        action_button::ActionButton,
        banners::{BannerKind, StatusBanner},
        icons::ActionIconName,
        modal::{
            ModalBusyLock, ModalConfig, ModalSize, dialog_footer_row, dialog_section_card,
            open_modal_dialog,
        },
    },
};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, Entity, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled,
    TestSupportExt, Window,
    base::StyledExt,
    component::{
        WindowExt,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::{
    annotations::{
        Annotation, AnnotationKind, AnnotationTag, AnnotationTagColor, AnnotationTagStyle,
        AnnotationUpdate,
    },
    facade::BackendFacade,
};
use neondojo_i18n::{I18n, Param};
use std::rc::Rc;

mod cloud;

use cloud::{TagCloud, TagCloudItem, tag_cloud, tag_color_swatches};
pub(crate) use cloud::{edit_tag_cloud, edit_tag_cloud_with_filter, tag_badge, tag_color, tag_dot};

pub(crate) fn lowercase_tag(text: &str) -> String {
    text.trim().to_lowercase()
}

pub(crate) fn tag_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(lowercase_tag)
        .filter(|tag| !tag.is_empty())
        .collect()
}

pub(crate) fn toggle_tag_line(text: &str, tag: &str) -> String {
    let mut tags = tag_lines(text);
    if tags.iter().any(|name| name == tag) {
        tags.retain(|name| name != tag);
    } else {
        tags.push(tag.to_owned());
    }
    tags.join("\n")
}

enum CatalogEdit {
    Create(String),
    Rename {
        old: String,
        new: String,
    },
    Remove(AnnotationTag),
    SetColor {
        name: String,
        color: Option<AnnotationTagColor>,
    },
}

enum CatalogResult {
    Select(Option<String>),
    Recolor,
}

struct TagManager {
    facade: BackendFacade,
    entries: Vec<AnnotationTag>,
    loaded: bool,
    selected: Option<String>,
    name: gpui_kit::Entity<InputState>,
    pending_removal: Option<AnnotationTag>,
    sort_by_usage: bool,
    unused_only: bool,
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
            loaded: false,
            selected: None,
            name,
            pending_removal: None,
            sort_by_usage: false,
            unused_only: false,
            error: None,
            busy: busy.clone(),
            on_change: Rc::new(on_change),
        };
        cx.observe(&view.name, |_: &mut TagManager, _, cx| cx.notify())
            .detach();
        cx.subscribe_in(&view.name, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.save_name(window, cx);
            }
        })
        .detach();
        view.load(window, cx);
        view
    });
    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(title)
            .size(ModalSize::Wide)
            .busy_lock(busy),
        move |_, _| view.clone().into_any_element(),
        None::<fn(&mut Window, &mut App) -> AnyElement>,
        None,
    );
}

impl TagManager {
    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let facade = self.facade.clone();
        let task = TokioBridge::read(
            cx,
            move || async move { facade.annotation_tag_catalog().await },
        );
        self.busy
            .run_task(task, window, cx, |view: &mut Self, result, _, _| {
                view.loaded = true;
                match result {
                    Ok(entries) => {
                        if view
                            .selected
                            .as_ref()
                            .is_some_and(|s| !entries.iter().any(|entry| &entry.name == s))
                        {
                            view.selected = None;
                        }
                        view.entries = entries;
                    }
                    Err(failure) => view.error = Some(failure.message),
                }
            })
            .detach();
    }

    fn select(&mut self, name: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |input, cx| {
            input.set_value(name.clone().unwrap_or_default(), window, cx)
        });
        self.selected = name;
        self.pending_removal = None;
        self.error = None;
        cx.notify();
    }

    fn request_removal(&mut self, tag: AnnotationTag, cx: &mut Context<Self>) {
        if !self.busy.is_busy_cx(cx) && self.pending_removal.is_none() {
            self.pending_removal = Some(tag);
            cx.notify();
        }
    }

    fn save_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = lowercase_tag(&self.name.read(cx).value());
        if self.pending_removal.is_some()
            || name.is_empty()
            || self.selected.as_ref() == Some(&name)
        {
            return;
        }
        let edit = match &self.selected {
            Some(old) => CatalogEdit::Rename {
                old: old.clone(),
                new: name,
            },
            None => CatalogEdit::Create(name),
        };
        self.apply(edit, window, cx);
    }

    fn apply(&mut self, edit: CatalogEdit, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        self.busy.set_busy_cx(true, cx);
        self.pending_removal = None;
        self.error = None;
        let facade = self.facade.clone();
        let task = TokioBridge::write(cx, move || async move {
            match edit {
                CatalogEdit::Create(name) => facade
                    .create_annotation_tag(name)
                    .await
                    .map(|name| CatalogResult::Select(Some(name))),
                CatalogEdit::Rename { old, new } => facade
                    .rename_annotation_tag(old, new)
                    .await
                    .map(|name| CatalogResult::Select(Some(name))),
                CatalogEdit::Remove(tag) => facade
                    .remove_annotation_tag(tag.name, tag.uses)
                    .await
                    .map(|()| CatalogResult::Select(None)),
                CatalogEdit::SetColor { name, color } => facade
                    .set_annotation_tag_color(name, color)
                    .await
                    .map(|()| CatalogResult::Recolor),
            }
        });
        self.busy
            .run_task(
                task,
                window,
                cx,
                |view: &mut Self, result, window, cx| match result {
                    Ok(result) => {
                        if let CatalogResult::Select(name) = result {
                            view.select(name, window, cx);
                        }
                        (view.on_change)(cx);
                        view.load(window, cx);
                    }
                    Err(failure) => {
                        view.error = Some(failure.message);
                        if failure.revision_conflict {
                            view.load(window, cx);
                        }
                    }
                },
            )
            .detach();
    }
}

impl Render for TagManager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let palette = NeonTheme::current_palette(cx);
        let t = |key| I18n::t(locale, "annotation", key);
        let busy = self.busy.is_busy_cx(cx);
        let confirm = self.pending_removal.is_some();
        let selected = self
            .entries
            .iter()
            .find(|entry| Some(&entry.name) == self.selected.as_ref())
            .cloned();
        let name = lowercase_tag(&self.name.read(cx).value());
        let unchanged = selected.as_ref().is_some_and(|entry| entry.name == name);
        let mut entries = self
            .entries
            .iter()
            .filter(|entry| !self.unused_only || entry.uses == 0)
            .collect::<Vec<_>>();
        if self.sort_by_usage {
            entries.sort_by_key(|entry| std::cmp::Reverse(entry.uses));
        }
        let choice = tag_cloud(
            TagCloud {
                id: "tag-manager-cloud",
                tags: entries
                    .into_iter()
                    .map(|tag| TagCloudItem {
                        name: &tag.name,
                        color: tag.color,
                        uses: Some(tag.uses),
                    })
                    .collect(),
                selected: self.selected.as_slice(),
                disabled: busy || confirm,
                max_height: px(230.),
                external_query: None,
            },
            |view, name, window, cx| view.select(Some(name.to_owned()), window, cx),
            Some(|view: &mut Self, name, cx| {
                if let Some(tag) = view.entries.iter().find(|tag| tag.name == name).cloned() {
                    view.request_removal(tag, cx);
                }
            }),
            window,
            cx,
        );
        let editing = selected.is_some();
        let unused_count = self.entries.iter().filter(|entry| entry.uses == 0).count();
        let total_badge = self
            .loaded
            .then(|| SharedString::from(self.entries.len().to_string()));
        let active_tag = self.pending_removal.as_ref().or(selected.as_ref());
        let editor_title: SharedString = match active_tag {
            Some(tag) => SharedString::from(tag.name.clone()),
            None => SharedString::from(t("newTag")),
        };
        let editor_badge = active_tag.map(|tag| {
            SharedString::from(I18n::format(
                locale,
                "annotation",
                "tagUses",
                &[("count", Param::from(tag.uses))],
            ))
        });
        let unused_label: SharedString = if unused_count > 0 {
            SharedString::from(format!("{} ({unused_count})", t("unusedTags")))
        } else {
            SharedString::from(t("unusedTags"))
        };

        let catalog_card = dialog_section_card(t("manageTags"), total_badge, palette)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .flex_wrap()
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(6.))
                            .flex_wrap()
                            .child(
                                ActionButton::new("tag-manager-sort")
                                    .label(t("sortTagsByUsage"))
                                    .palette(palette)
                                    .active(self.sort_by_usage)
                                    .disabled(busy || confirm)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.sort_by_usage = !view.sort_by_usage;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                ActionButton::new("tag-manager-unused")
                                    .label(unused_label)
                                    .palette(palette)
                                    .active(self.unused_only)
                                    .disabled(busy || confirm)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.unused_only = !view.unused_only;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        ActionButton::new("tag-manager-new")
                            .icon(ActionIconName::Add)
                            .label(t("newTag"))
                            .palette(palette)
                            .disabled(busy || confirm)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.select(None, window, cx);
                                view.name.update(cx, |input, cx| input.focus(window, cx));
                            })),
                    ),
            )
            .child(if !self.loaded && busy {
                div()
                    .py(px(16.))
                    .text_body()
                    .text_color(palette.muted)
                    .child(I18n::t(locale, "library", "loading"))
                    .into_any_element()
            } else {
                choice.into_any_element()
            });

        let editor_card = dialog_section_card(editor_title, editor_badge, palette)
            .when(!confirm, |el| {
                el.child(
                    div()
                        .v_flex()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_meta()
                                .text_color(palette.muted)
                                .child(t("tagName")),
                        )
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div().flex_1().min_w_0().child(
                                        Input::new(&self.name)
                                            .id("tag-manager-name")
                                            .aria_label(t("tagName"))
                                            .disabled(busy),
                                    ),
                                )
                                .child(
                                    ActionButton::new("tag-manager-save")
                                        .icon(ActionIconName::Save)
                                        .label(t(if editing { "renameTag" } else { "createTag" }))
                                        .palette(palette)
                                        .primary()
                                        .disabled(busy || name.is_empty() || unchanged)
                                        .on_click(cx.listener(|view, _, window, cx| {
                                            view.save_name(window, cx)
                                        })),
                                )
                                .when_some(selected.clone(), |row, tag| {
                                    row.child(
                                        ActionButton::new("tag-manager-delete")
                                            .icon(ActionIconName::Delete)
                                            .label(t("deleteTag"))
                                            .palette(palette)
                                            .danger()
                                            .disabled(busy)
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.request_removal(tag.clone(), cx);
                                            })),
                                    )
                                }),
                        ),
                )
            })
            .when_some(selected.as_ref().filter(|_| !confirm), |el, tag| {
                let name = tag.name.clone();
                let color = tag.color;
                el.child(tag_color_swatches(
                    color,
                    busy,
                    cx.listener(move |view, &new_color, window, cx| {
                        if new_color != color {
                            view.apply(
                                CatalogEdit::SetColor {
                                    name: name.clone(),
                                    color: new_color,
                                },
                                window,
                                cx,
                            );
                        }
                    }),
                    cx,
                ))
            })
            .when_some(self.pending_removal.clone(), |el, tag| {
                let message = I18n::format(
                    locale,
                    "annotation",
                    "confirmDeleteTag",
                    &[
                        ("tag", Param::from(tag.name.as_str())),
                        ("count", Param::from(tag.uses)),
                    ],
                );
                el.child(
                    div()
                        .v_flex()
                        .gap(px(10.))
                        .p(px(10.))
                        .rounded(px(6.))
                        .bg(palette.danger_bg)
                        .border_1()
                        .border_color(palette.danger_border)
                        .child(
                            div()
                                .id("tag-manager-delete-message")
                                .role(Role::Label)
                                .aria_label(message.clone())
                                .test_support()
                                .text_body()
                                .text_color(palette.danger_text)
                                .child(message),
                        )
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    ActionButton::new("tag-manager-keep")
                                        .label(I18n::t(locale, "library", "cancel"))
                                        .palette(palette)
                                        .on_click(cx.listener(|view, _, _, cx| {
                                            view.pending_removal = None;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    ActionButton::new("tag-manager-confirm-delete")
                                        .icon(ActionIconName::Delete)
                                        .label(t("deleteTag"))
                                        .palette(palette)
                                        .danger_solid()
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.apply(
                                                CatalogEdit::Remove(tag.clone()),
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                )
            });

        div()
            .v_flex()
            .gap(px(12.))
            .when_some(self.error.clone(), |el, message| {
                el.child(
                    StatusBanner::new("tag-manager-error", BannerKind::Error, message)
                        .palette(palette),
                )
            })
            .child(catalog_card)
            .child(editor_card)
            .child(
                dialog_footer_row(palette).child(
                    ActionButton::new("tag-manager-close")
                        .label(I18n::t(locale, "recurring-mistakes", "close"))
                        .palette(palette)
                        .disabled(busy)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    }
}

pub(crate) fn new_tag_input(
    initial: String,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextareaState> {
    cx.new(|cx| {
        TextareaState::new(window, cx)
            .rows(4)
            .placeholder(I18n::t(current_locale(cx), "annotation", "tagEntryLines"))
            .default_value(initial)
    })
}

pub(crate) struct TagEditor<'a> {
    pub title: &'static str,
    pub input: &'a Entity<TextareaState>,
    pub input_id: &'static str,
    pub cloud_id: &'static str,
    pub styles: &'a [AnnotationTagStyle],
    pub disabled: bool,
}

pub(crate) fn render_tag_editor<V: 'static>(
    editor: TagEditor<'_>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Div {
    let locale = current_locale(cx);
    let p = NeonTheme::current_palette(cx);
    let label = |key| I18n::t(locale, "annotation", key);
    let selected = tag_lines(&editor.input.read(cx).value());
    let pick_input = editor.input.clone();
    let picker = edit_tag_cloud(
        editor.cloud_id,
        editor.styles,
        &selected,
        editor.disabled,
        move |_, tag, window, cx| {
            pick_input.update(cx, |field, cx| {
                field.set_value(toggle_tag_line(&field.value(), tag), window, cx);
            });
        },
        window,
        cx,
    );
    let clear_input = editor.input.clone();
    div()
        .v_flex()
        .gap(px(12.))
        .child(
            dialog_section_card(
                editor.title,
                Some(SharedString::from(selected.len().to_string())),
                p,
            )
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_meta()
                            .text_color(p.muted)
                            .child(label("tagNamesHint")),
                    )
                    .when(!selected.is_empty(), |row| {
                        row.child(
                            ActionButton::new(SharedString::from(format!(
                                "{}-clear",
                                editor.input_id
                            )))
                            .icon(ActionIconName::Clear)
                            .tooltip(label("clearTags"))
                            .ghost()
                            .dense_nav()
                            .palette(p)
                            .disabled(editor.disabled)
                            .on_click(move |_, window, cx| {
                                clear_input.update(cx, |field, cx| {
                                    field.set_value(String::new(), window, cx);
                                });
                            }),
                        )
                    }),
            )
            .child(
                div().id(editor.input_id).test_support().child(
                    Textarea::new(editor.input)
                        .accessibility_id(editor.input_id)
                        .aria_label(editor.title)
                        .disabled(editor.disabled),
                ),
            ),
        )
        .child(dialog_section_card(label("chooseTag"), None, p).child(picker))
}

struct RecordTagEditor {
    kind: AnnotationKind,
    id: uuid::Uuid,
    annotation: Option<Annotation>,
    field: Entity<TextareaState>,
    tag_styles: Vec<AnnotationTagStyle>,
    facade: BackendFacade,
    busy: ModalBusyLock,
    error: Option<SharedString>,
    on_change: Rc<dyn Fn(&mut App)>,
}

pub(crate) fn open_record_tags(
    kind: AnnotationKind,
    id: uuid::Uuid,
    title: &'static str,
    facade: BackendFacade,
    on_change: impl Fn(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let busy = ModalBusyLock::new_entity(true, cx);
    let field = new_tag_input(String::new(), window, cx);
    let data = facade.clone();
    let task = TokioBridge::read(cx, move || async move {
        let (annotation, styles) =
            tokio::join!(data.get_annotations(kind, id), data.annotation_tag_styles());
        annotation.map(|annotation| (annotation, styles.unwrap_or_default()))
    });
    let view = cx.new(|cx: &mut Context<RecordTagEditor>| {
        cx.observe(&field, |_, _, cx| cx.notify()).detach();
        busy.run_task(
            task,
            window,
            cx,
            |view: &mut RecordTagEditor, result, window, cx| match result {
                Ok((annotation, styles)) => {
                    view.field.update(cx, |input, cx| {
                        input.set_value(annotation.tags.join("\n"), window, cx)
                    });
                    view.tag_styles = styles;
                    view.annotation = Some(annotation);
                }
                Err(failure) => view.error = Some(failure.message),
            },
        )
        .detach();
        RecordTagEditor {
            kind,
            id,
            annotation: None,
            field,
            tag_styles: Vec::new(),
            facade,
            busy: busy.clone(),
            error: None,
            on_change: Rc::new(on_change),
        }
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

impl RecordTagEditor {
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
        let kind = self.kind;
        let id = self.id;
        let facade = self.facade.clone();
        let task = TokioBridge::write(cx, move || async move {
            facade.save_annotations(kind, id, update).await
        });
        self.error = None;
        self.busy
            .run_task(
                task,
                window,
                cx,
                |view: &mut Self, result, window, cx| match result {
                    Ok(_) => {
                        (view.on_change)(cx);
                        window.close_dialog(cx);
                    }
                    Err(failure) => view.error = Some(failure.message),
                },
            )
            .detach();
    }
}

impl Render for RecordTagEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let busy = self.busy.is_busy_cx(cx);
        let ready = !busy && self.annotation.is_some();
        div()
            .v_flex()
            .gap(px(12.))
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.platform && event.keystroke.key == "enter" {
                    cx.stop_propagation();
                    view.save(window, cx);
                }
            }))
            .when_some(self.error.clone(), |el, error| {
                el.child(StatusBanner::new("record-tag-error", BannerKind::Error, error).palette(p))
            })
            .when(self.annotation.is_some(), |el| {
                el.child(render_tag_editor(
                    TagEditor {
                        title: I18n::t(locale, "annotation", "tags"),
                        input: &self.field,
                        input_id: "record-tag-lines",
                        cloud_id: "record-tag-cloud",
                        styles: &self.tag_styles,
                        disabled: !ready,
                    },
                    window,
                    cx,
                ))
            })
            .when(self.annotation.is_none() && busy, |el| {
                el.child(
                    div()
                        .text_body()
                        .text_color(p.muted)
                        .child(I18n::t(locale, "library", "loading")),
                )
            })
            .child(
                dialog_footer_row(p)
                    .child(
                        ActionButton::new("record-tag-cancel")
                            .label(I18n::t(locale, "library", "cancel"))
                            .palette(p)
                            .disabled(busy)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("record-tag-save")
                            .icon(ActionIconName::Save)
                            .label(I18n::t(locale, "library", "save"))
                            .shortcut("Cmd+Enter")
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

    #[gpui_kit::test]
    fn right_click_delete_confirms_the_clicked_tag_and_its_usage(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{WindowOptions, base::Root, test::TestWindowExt};
        use neondojo::runtime::{CoreConfig, CoreRuntime};

        struct ModalHost;

        impl Render for ModalHost {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full()
            }
        }

        let (tokio, window_handle) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            TokioBridge::init(cx).unwrap();
            let (window_handle, _) =
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    let host = cx.new(|_| ModalHost);
                    cx.new(|cx| Root::new(host, window, cx))
                })
                .unwrap();
            (TokioBridge::handle(cx), window_handle)
        });
        let directory = tempfile::tempdir().unwrap();
        let runtime = tokio
            .block_on(CoreRuntime::start(CoreConfig::on_library(
                directory.path().join("tags.sqlite3"),
            )))
            .unwrap();
        cx.update_window(window_handle, |_, window, cx| {
            let view = cx.new(|cx| TagManager {
                facade: runtime.facade(),
                entries: vec![
                    AnnotationTag {
                        name: "bearoff".into(),
                        uses: 1,
                        color: None,
                    },
                    AnnotationTag {
                        name: "opening".into(),
                        uses: 3,
                        color: None,
                    },
                ],
                loaded: true,
                selected: None,
                name: localized_input("annotation", "tagName", window, cx),
                pending_removal: None,
                sort_by_usage: false,
                unused_only: false,
                error: None,
                busy: ModalBusyLock::new_entity(false, cx),
                on_change: Rc::new(|_| panic!("the catalog must remain intact until confirmation")),
            });
            let title = I18n::t(current_locale(cx), "annotation", "manageTags");
            open_modal_dialog(
                window,
                cx,
                ModalConfig::new(title).size(ModalSize::Wide),
                move |_, _| view.clone().into_any_element(),
                None::<fn(&mut Window, &mut App) -> AnyElement>,
                None,
            );
            window.render_frame(cx);
            window.click("tag-cloud-bearoff", cx);
            window.right_click("tag-cloud-opening", cx);
        })
        .unwrap();
        cx.run_until_parked();

        cx.update_window(window_handle, |_, window, cx| {
            window.render_frame(cx);
            let locale = current_locale(cx);
            let item = window.within("popup-menu").find(0usize);
            assert_eq!(
                item.label(),
                Some(I18n::t(locale, "annotation", "deleteTag"))
            );
            assert!(window.try_find("tag-manager-confirm-delete").is_none());

            window.within("popup-menu").click(0usize, cx);
        })
        .unwrap();
        cx.run_until_parked();

        cx.update_window(window_handle, |_, window, cx| {
            window.render_frame(cx);
            let confirmation = I18n::format(
                current_locale(cx),
                "annotation",
                "confirmDeleteTag",
                &[
                    ("tag", Param::from("opening")),
                    ("count", Param::from(3_i64)),
                ],
            );
            let message = window.find("tag-manager-delete-message");
            assert!(message.visible());
            assert_eq!(message.label(), Some(confirmation.as_str()));
            assert!(window.find("tag-manager-confirm-delete").visible());
            window.click("tag-manager-keep", cx);
            window.render_frame(cx);
            assert!(window.try_find("tag-manager-confirm-delete").is_none());
            assert!(window.find("tag-cloud-opening").visible());
            assert_eq!(window.find("tag-cloud-bearoff").checked(), Some(true));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn interrupted_tasks_unlock_the_tag_dialogs_and_show_an_error(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::WindowOptions;

        let (window, facade) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            crate::i18n::set_locale(neondojo_i18n::Locale::De, cx);
            let (window, _) = gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| gpui_kit::Empty)
            })
            .unwrap();
            (
                window,
                crate::app_context::connect_interrupted_test_backend(cx),
            )
        });
        let message = I18n::t(neondojo_i18n::Locale::De, "app", "error.taskInterrupted");
        let (manager, editor) = cx
            .update_window(window, |_, window, cx| {
                let manager = cx.new(|cx| TagManager {
                    facade: facade.clone(),
                    entries: Vec::new(),
                    loaded: false,
                    selected: None,
                    name: localized_input("annotation", "tagName", window, cx),
                    pending_removal: None,
                    sort_by_usage: false,
                    unused_only: false,
                    error: None,
                    busy: ModalBusyLock::new_entity(false, cx),
                    on_change: Rc::new(|_| panic!("an interrupted edit changes nothing")),
                });
                let id = uuid::Uuid::new_v4();
                let editor = cx.new(|cx| RecordTagEditor {
                    kind: AnnotationKind::Match,
                    id,
                    annotation: Some(Annotation {
                        id: None,
                        target_kind: AnnotationKind::Match,
                        target_id: id,
                        tags: Vec::new(),
                        comment: String::new(),
                        version: 0,
                        updated_at: None,
                    }),
                    field: new_tag_input("race".into(), window, cx),
                    tag_styles: Vec::new(),
                    facade,
                    busy: ModalBusyLock::new_entity(false, cx),
                    error: None,
                    on_change: Rc::new(|_| panic!("an interrupted save changes nothing")),
                });
                manager.update(cx, |view, cx| view.load(window, cx));
                editor.update(cx, |view, cx| view.save(window, cx));
                assert!(
                    manager.read(cx).busy.is_busy_cx(cx) && editor.read(cx).busy.is_busy_cx(cx)
                );
                (manager, editor)
            })
            .unwrap();
        cx.run_until_parked();
        cx.read(|cx| {
            let (manager, editor) = (manager.read(cx), editor.read(cx));
            assert!(manager.loaded);
            assert!(!manager.busy.is_busy_cx(cx) && !editor.busy.is_busy_cx(cx));
            assert_eq!(manager.error.as_deref(), Some(message));
            assert_eq!(editor.error.as_deref(), Some(message));
        });
    }

    #[test]
    fn clicking_a_tag_toggles_it_and_keeps_custom_tags_lowercase() {
        let tags = toggle_tag_line(" Race \nHolding Game\n", "bearoff");
        assert_eq!(tag_lines(&tags), ["race", "holding game", "bearoff"]);
        assert_eq!(
            tag_lines(&toggle_tag_line(&tags, "race")),
            ["holding game", "bearoff"]
        );
    }
}
