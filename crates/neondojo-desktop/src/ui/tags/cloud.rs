use crate::{
    i18n::{current_locale, localized_input},
    theme::{NeonPalette, NeonTheme, NeonTypographyExt},
    ui::action_button::ActionButton,
};
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, Hsla, InteractiveElement, IntoElement, ParentElement,
    Pixels, Role, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    base::{Button, StyledExt},
    component::{
        input::{Input, InputEvent, InputState},
        menu::{ContextMenuExt, PopupMenuItem},
    },
    div,
    prelude::FluentBuilder,
    px, rgb,
};
use neondojo::annotations::{AnnotationTagColor, AnnotationTagStyle};
use neondojo_i18n::I18n;
use std::rc::Rc;

const TAGS_AT_A_TIME: usize = 48;

pub(crate) fn tag_color(styles: &[AnnotationTagStyle], name: &str) -> Option<AnnotationTagColor> {
    styles
        .binary_search_by(|tag| tag.name.as_str().cmp(name))
        .ok()
        .and_then(|index| styles[index].color)
}

fn swatch(color: AnnotationTagColor) -> Hsla {
    use AnnotationTagColor::*;
    rgb(match color {
        Red => 0xe34954,
        Orange => 0xf58e35,
        Yellow => 0xe5b700,
        Green => 0x37a45f,
        Cyan => 0x19a8b8,
        Blue => 0x427feb,
        Purple => 0x9664d9,
        Pink => 0xd9539a,
    })
    .into()
}

pub(crate) fn tag_dot(color: AnnotationTagColor) -> Div {
    div()
        .flex_none()
        .size(px(9.))
        .rounded_full()
        .bg(swatch(color))
}

pub(crate) fn tag_badge(
    name: &str,
    color: Option<AnnotationTagColor>,
    palette: NeonPalette,
) -> Div {
    div()
        .h_flex()
        .items_center()
        .gap(px(4.))
        .px(px(6.))
        .py(px(2.))
        .rounded(px(4.))
        .bg(palette.surface_alt)
        .border_1()
        .border_color(palette.border)
        .text_micro()
        .text_color(palette.text)
        .children(color.map(tag_dot))
        .child(SharedString::from(name))
}

pub(super) fn tag_color_swatches(
    current: Option<AnnotationTagColor>,
    disabled: bool,
    on_change: impl Fn(&Option<AnnotationTagColor>, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let locale = current_locale(cx);
    let palette = NeonTheme::current_palette(cx);
    let label = I18n::t(locale, "annotation", "tagColor");
    let on_change = Rc::new(on_change);
    div()
        .id("tag-manager-colors")
        .role(Role::Group)
        .test_support()
        .aria_label(label)
        .v_flex()
        .gap(px(4.))
        .child(div().text_label().text_color(palette.muted).child(label))
        .child(
            div().h_flex().flex_wrap().gap(px(6.)).children(
                std::iter::once(None)
                    .chain(AnnotationTagColor::ALL.map(Some))
                    .map(|color| {
                        let id = color.map_or("none", AnnotationTagColor::as_str);
                        let title = match color {
                            None => I18n::t(locale, "annotation", "tagColorNone"),
                            Some(AnnotationTagColor::Pink) => {
                                I18n::t(locale, "annotation", "tagColorPink")
                            }
                            Some(color) => I18n::t(locale, "profile", color.as_str()),
                        };
                        let callback = on_change.clone();
                        let selected = color == current;
                        Button::new(SharedString::from(format!("tag-manager-color-{id}")))
                            .accessibility_label(title)
                            .aria_toggled(selected.into())
                            .tab_index(0)
                            .disabled(disabled)
                            .h_flex()
                            .items_center()
                            .gap(px(4.))
                            .px(px(7.))
                            .py(px(3.))
                            .rounded(px(5.))
                            .bg(if selected {
                                palette.selected
                            } else {
                                palette.surface_alt
                            })
                            .border_1()
                            .border_color(if selected {
                                palette.accent
                            } else {
                                palette.border
                            })
                            .focus_visible(move |style| style.border_color(palette.accent))
                            .hover(move |style| style.bg(palette.selected))
                            .cursor_pointer()
                            .text_meta()
                            .text_color(palette.text)
                            .children(color.map(tag_dot))
                            .child(title)
                            .when(selected, |button| button.child("✓"))
                            .on_click(move |_, window, cx| callback(&color, window, cx))
                    }),
            ),
        )
        .into_any_element()
}

struct CloudSearch {
    input: Entity<InputState>,
    limit: usize,
}

pub(super) struct TagCloudItem<'a> {
    pub name: &'a str,
    pub color: Option<AnnotationTagColor>,
    pub uses: Option<i64>,
}

pub(super) struct TagCloud<'a> {
    pub id: &'static str,
    pub tags: Vec<TagCloudItem<'a>>,
    pub selected: &'a [String],
    pub disabled: bool,
    pub max_height: Pixels,
    /// When `Some`, filters tags by this external query and omits the redundant internal search input.
    pub external_query: Option<&'a str>,
}

pub(crate) fn edit_tag_cloud<V: 'static>(
    id: &'static str,
    tags: &[AnnotationTagStyle],
    selected: &[String],
    disabled: bool,
    on_pick: impl Fn(&mut V, &str, &mut Window, &mut Context<V>) + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) -> AnyElement {
    edit_tag_cloud_with_filter(id, tags, selected, disabled, None, on_pick, window, cx)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn edit_tag_cloud_with_filter<V: 'static>(
    id: &'static str,
    tags: &[AnnotationTagStyle],
    selected: &[String],
    disabled: bool,
    external_query: Option<&str>,
    on_pick: impl Fn(&mut V, &str, &mut Window, &mut Context<V>) + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) -> AnyElement {
    tag_cloud(
        TagCloud {
            id,
            tags: tags
                .iter()
                .map(|tag| TagCloudItem {
                    name: &tag.name,
                    color: tag.color,
                    uses: None,
                })
                .collect(),
            selected,
            disabled,
            max_height: px(120.),
            external_query,
        },
        on_pick,
        None,
        window,
        cx,
    )
}

type TagAction<V> = fn(&mut V, &str, &mut Context<V>);

pub(super) fn tag_cloud<V: 'static>(
    cloud: TagCloud<'_>,
    on_pick: impl Fn(&mut V, &str, &mut Window, &mut Context<V>) + 'static,
    on_delete: Option<TagAction<V>>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> AnyElement {
    let locale = current_locale(cx);
    let palette = NeonTheme::current_palette(cx);
    let owner = cx.weak_entity();
    let state = window.use_keyed_state((cloud.id, cx.entity_id().as_u64()), cx, |window, cx| {
        let input = localized_input("annotation", "searchTags", window, cx);
        cx.subscribe(&input, |state: &mut CloudSearch, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                state.limit = TAGS_AT_A_TIME;
                cx.notify();
            }
        })
        .detach();
        CloudSearch {
            input,
            limit: TAGS_AT_A_TIME,
        }
    });

    let input = state.read(cx).input.clone();
    let limit = state.read(cx).limit;
    let query = cloud
        .external_query
        .map(|q| q.trim().to_lowercase())
        .unwrap_or_else(|| input.read(cx).value().trim().to_lowercase());
    let mut matching = cloud
        .tags
        .into_iter()
        .filter(|tag| tag.name.contains(&query));
    let tags = matching.by_ref().take(limit).collect::<Vec<_>>();
    let has_more = matching.next().is_some();
    let empty = tags.is_empty();
    let on_pick = Rc::new(on_pick);
    let cloud_body = div()
        .id("tag-cloud-scroll")
        .max_h(cloud.max_height)
        .overflow_y_scroll()
        .child(
            div()
                .h_flex()
                .min_w_0()
                .flex_wrap()
                .gap(px(5.))
                .p(px(2.))
                .children(tags.into_iter().map(|tag| {
                    let selected = cloud.selected.iter().any(|name| name == tag.name);
                    let name = SharedString::from(tag.name);
                    let target = name.clone();
                    let callback = on_pick.clone();
                    let click_owner = owner.clone();
                    let chip = Button::new(SharedString::from(format!("tag-cloud-{}", tag.name)))
                        .accessibility_label(name.clone())
                        .aria_toggled(selected.into())
                        .disabled(cloud.disabled)
                        .tab_index(0)
                        .h_flex()
                        .flex_none()
                        .max_w_full()
                        .items_center()
                        .gap(px(5.))
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(if selected {
                            palette.accent
                        } else {
                            palette.border
                        })
                        .bg(if selected {
                            palette.selected
                        } else {
                            palette.surface_alt
                        })
                        .focus_visible(move |style| style.border_color(palette.accent))
                        .hover(move |style| style.bg(palette.selected))
                        .cursor_pointer()
                        .text_color(palette.text)
                        .text_meta()
                        .children(tag.color.map(tag_dot))
                        .child(div().min_w_0().truncate().child(name.clone()))
                        .when_some(tag.uses, |button, uses| {
                            button.child(
                                div()
                                    .text_micro()
                                    .text_color(palette.muted)
                                    .child(uses.to_string()),
                            )
                        })
                        .when(selected, |button| button.child("✓"))
                        .on_click(move |_, w, cx| {
                            let _ = click_owner.update(cx, |view, cx| {
                                callback(view, &target, w, cx);
                                cx.notify();
                            });
                        });
                    if let Some(delete) = on_delete.filter(|_| !cloud.disabled) {
                        let owner = owner.clone();
                        let label = I18n::t(locale, "annotation", "deleteTag");
                        chip.context_menu(move |menu, _, _| {
                            let owner = owner.clone();
                            let name = name.clone();
                            menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                                let _ = owner.update(cx, |view, cx| {
                                    delete(view, &name, cx);
                                });
                            }))
                        })
                        .into_any_element()
                    } else {
                        chip.into_any_element()
                    }
                })),
        );

    div()
        .id(cloud.id)
        .role(Role::Group)
        .aria_label(I18n::t(locale, "annotation", "chooseTag"))
        .test_support()
        .v_flex()
        .gap(px(5.))
        .when(cloud.external_query.is_none(), |panel| {
            panel.child(
                Input::new(&input)
                    .id("tag-cloud-search")
                    .aria_label(I18n::t(locale, "annotation", "searchTags"))
                    .disabled(cloud.disabled),
            )
        })
        .when(empty, |panel| {
            panel.child(div().text_meta().text_color(palette.muted).child(I18n::t(
                locale,
                "annotation",
                "noMatchingTags",
            )))
        })
        .when(!empty, |panel| panel.child(cloud_body))
        .when(has_more, |panel| {
            panel.child(
                ActionButton::new("tag-cloud-more")
                    .label(I18n::t(locale, "annotation", "moreTags"))
                    .palette(palette)
                    .compact()
                    .disabled(cloud.disabled)
                    .on_click(move |_, _, cx| {
                        state.update(cx, |search, cx| {
                            search.limit += TAGS_AT_A_TIME;
                            cx.notify();
                        });
                    }),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext, Render, TestAppContext, test::TestWindowExt};

    #[derive(Default)]
    struct Picker {
        selected: Vec<String>,
    }

    impl Render for Picker {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            edit_tag_cloud(
                "test-tag-cloud",
                &[
                    AnnotationTagStyle {
                        name: "bearoff".into(),
                        color: Some(AnnotationTagColor::Blue),
                    },
                    AnnotationTagStyle {
                        name: "opening".into(),
                        color: None,
                    },
                ],
                &self.selected,
                false,
                |view, tag, _, _| {
                    if view.selected.iter().any(|name| name == tag) {
                        view.selected.retain(|name| name != tag);
                    } else {
                        view.selected.push(tag.to_owned());
                    }
                },
                window,
                cx,
            )
        }
    }

    #[gpui_kit::test]
    fn cloud_search_keeps_selections_and_chips_can_be_toggled(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
        });
        let handle = cx.add_window(|_, _| Picker::default());
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("tag-cloud-opening", cx);
            window.render_frame(cx);
            assert_eq!(window.find("tag-cloud-opening").checked(), Some(true));
            window.click("tag-cloud-search", cx);
            window.input("BEAR", cx);
            window.render_frame(cx);
            assert!(window.try_find("tag-cloud-opening").is_none());
            window.click("tag-cloud-bearoff", cx);
            window.render_frame(cx);
            assert_eq!(window.find("tag-cloud-bearoff").checked(), Some(true));
            window.click("tag-cloud-search", cx);
            window.press("cmd-a", cx);
            window.press("backspace", cx);
            window.render_frame(cx);
            assert_eq!(window.find("tag-cloud-opening").checked(), Some(true));
            window.click("tag-cloud-opening", cx);
            window.render_frame(cx);
            assert_eq!(window.find("tag-cloud-opening").checked(), Some(false));
        })
        .unwrap();
    }
}
