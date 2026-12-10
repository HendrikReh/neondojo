//! Settings → Profiles panel.
//!
//! Supports listing, creating, renaming, overwriting, activating, deleting, and
//! restoring named configuration profiles, displaying live field diffs against
//! the saved profile snapshot, and resolving 409 revision conflicts.

use crate::i18n::{UiText, current_locale};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{ModalBusyLock, ModalConfig, ModalSize, open_modal_dialog};
use crate::ui::table::{
    self,
    ColumnWidth::{Fill, Fixed},
};
use gpui_kit::{
    App, AppContext, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Window,
    base::StyledExt,
    component::{
        WindowExt,
        input::{Input, InputState},
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::configuration::{ConfigurationDifference, ConfigurationProfile};
use neondojo_i18n::{I18n, Locale, Param};
use serde_json::Value;
use std::rc::Rc;
use uuid::Uuid;

pub type ProfileActionHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;
pub type ProfileIdHandler = Rc<dyn Fn(Uuid, &mut Window, &mut App) + 'static>;
pub type ProfileRenameSubmitHandler = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;

/// Opens a destructive confirmation dialog (delete, overwrite, or restore)
/// stacked above Settings, gated by [`ModalBusyLock`] and a `DangerSolid` confirm CTA.
#[allow(clippy::too_many_arguments)]
pub fn open_profile_confirm_dialog(
    window: &mut Window,
    cx: &mut App,
    busy: ModalBusyLock,
    title_key: &'static str,
    message: String,
    confirm_key: &'static str,
    on_confirm: ProfileActionHandler,
) {
    let config = ModalConfig::new(UiText::localized("profile", title_key))
        .size(ModalSize::Compact)
        .busy_lock(busy.clone());
    let msg: SharedString = message.into();
    let busy_for_footer = busy;

    open_modal_dialog(
        window,
        cx,
        config,
        move |_, cx| {
            let palette = NeonTheme::current_palette(cx);
            div()
                .id("profile-confirm-dialog-body")
                .text_body()
                .text_color(palette.text)
                .child(msg.clone())
                .into_any_element()
        },
        Some(move |_: &mut Window, cx: &mut App| {
            let locale = current_locale(cx);
            let palette = NeonTheme::current_palette(cx);
            let is_busy = busy_for_footer.is_busy_cx(cx);
            let confirm_cb = on_confirm.clone();
            div()
                .h_flex()
                .gap(px(8.0))
                .child(
                    ActionButton::new("profile-confirm-cancel")
                        .label(I18n::t(locale, "profile", "cancel"))
                        .disabled(is_busy)
                        .palette(palette)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    ActionButton::new("profile-confirm-action")
                        .label(I18n::t(locale, "profile", confirm_key))
                        .danger_solid()
                        .disabled(is_busy)
                        .palette(palette)
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            confirm_cb(window, cx);
                        }),
                )
                .into_any_element()
        }),
        None,
    );
}

/// Opens a dedicated rename modal prefilled with the selected profile's current name.
pub fn open_profile_rename_dialog(
    window: &mut Window,
    cx: &mut App,
    busy: ModalBusyLock,
    current_name: String,
    on_submit: ProfileRenameSubmitHandler,
) {
    let locale = current_locale(cx);
    let name_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(I18n::t(locale, "profile", "name"))
            .default_value(current_name)
    });
    let error_state: Entity<Option<SharedString>> = cx.new(|_| None);

    let try_submit = Rc::new({
        let input = name_input.clone();
        let err_entity = error_state.clone();
        let on_submit = on_submit.clone();
        move |window: &mut Window, cx: &mut App| -> bool {
            let trimmed = input.read(cx).value().trim().to_string();
            if trimmed.is_empty() || trimmed.chars().count() > 80 {
                let locale = current_locale(cx);
                err_entity.update(cx, |slot, cx| {
                    *slot = Some(I18n::t(locale, "profile", "invalidName").into());
                    cx.notify();
                });
                return false;
            }
            err_entity.update(cx, |slot, cx| {
                *slot = None;
                cx.notify();
            });
            on_submit(trimmed, window, cx);
            true
        }
    });

    let submit_for_enter = try_submit.clone();
    let config = ModalConfig::new(UiText::localized("profile", "renameTitle"))
        .size(ModalSize::Compact)
        .busy_lock(busy.clone())
        .on_confirm(Rc::new(move |_, window, cx| submit_for_enter(window, cx)));

    let input_for_body = name_input;
    let err_for_body = error_state;
    let busy_for_footer = busy;

    open_modal_dialog(
        window,
        cx,
        config,
        move |_, cx| {
            let locale = current_locale(cx);
            let palette = NeonTheme::current_palette(cx);
            let err = err_for_body.read(cx).clone();
            let char_count = input_for_body.read(cx).value().chars().count();
            div()
                .id("profile-rename-dialog-body")
                .v_flex()
                .gap(px(8.0))
                .child(
                    div()
                        .v_flex()
                        .gap(px(4.0))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_label()
                                        .text_color(palette.muted)
                                        .child(I18n::t(locale, "library", "name")),
                                )
                                .child(
                                    div()
                                        .text_micro()
                                        .tabular_nums()
                                        .text_color(if char_count > 80 {
                                            palette.danger_text
                                        } else {
                                            palette.muted
                                        })
                                        .child(format!("{char_count} / 80")),
                                ),
                        )
                        .child(Input::new(&input_for_body).id("profile-rename-input")),
                )
                .when_some(err, |this, message| {
                    this.child(
                        div()
                            .text_meta()
                            .text_color(palette.danger_text)
                            .child(message),
                    )
                })
                .into_any_element()
        },
        Some(move |_: &mut Window, cx: &mut App| {
            let locale = current_locale(cx);
            let palette = NeonTheme::current_palette(cx);
            let is_busy = busy_for_footer.is_busy_cx(cx);
            let submit_cb = try_submit.clone();
            div()
                .h_flex()
                .gap(px(8.0))
                .child(
                    ActionButton::new("profile-rename-cancel")
                        .label(I18n::t(locale, "profile", "cancel"))
                        .disabled(is_busy)
                        .palette(palette)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    ActionButton::new("profile-rename-confirm")
                        .label(I18n::t(locale, "profile", "rename"))
                        .primary()
                        .disabled(is_busy)
                        .palette(palette)
                        .on_click(move |_, window, cx| {
                            if submit_cb(window, cx) {
                                window.close_dialog(cx);
                            }
                        }),
                )
                .into_any_element()
        }),
        None,
    );
}

/// Callbacks driving profile CRUD & 409 conflict recovery.
#[derive(Clone)]
pub struct ProfileSectionCallbacks {
    pub on_create: ProfileActionHandler,
    pub on_activate: ProfileIdHandler,
    pub on_overwrite: ProfileIdHandler,
    pub on_rename: ProfileIdHandler,
    pub on_delete: ProfileIdHandler,
    pub on_restore_all: ProfileActionHandler,
    pub on_reload_server: ProfileActionHandler,
}

/// Resolve how to leave a modified profile before submitting the activation.
pub(crate) fn confirm_profile_switch(
    name: &str,
    window: &mut Window,
    cx: &mut App,
) -> impl Future<Output = Option<neondojo::profiles::ProfileSourceAction>> + use<> {
    let locale = current_locale(cx);
    let detail = I18n::format(
        locale,
        "profile",
        "switchMessage",
        &[("name", Param::from(name))],
    );
    let choice = window.prompt(
        gpui_kit::PromptLevel::Warning,
        I18n::t(locale, "profile", "switchTitle"),
        Some(&detail),
        &[
            gpui_kit::PromptButton::ok(I18n::t(locale, "profile", "saveSwitch")),
            gpui_kit::PromptButton::new(I18n::t(locale, "profile", "discardSwitch")),
            gpui_kit::PromptButton::cancel(I18n::t(locale, "profile", "cancel")),
        ],
        cx,
    );
    async move {
        use neondojo::profiles::ProfileSourceAction;
        match choice.await {
            Ok(0) => Some(ProfileSourceAction::SaveCurrent),
            Ok(1) => Some(ProfileSourceAction::Keep),
            _ => None,
        }
    }
}

/// Translates a dotted `ConfigurationDifference.path` (e.g. `"appearance.ui_theme"`)
/// into a localized human-readable label using the `"profile"` message group.
pub fn format_diff_path(locale: Locale, path: &str) -> String {
    path.split('.')
        .map(|segment| I18n::try_t(locale, "profile", segment).unwrap_or(segment))
        .collect::<Vec<_>>()
        .join(" › ")
}

/// Formats a JSON configuration value concisely for the diff table.
pub fn format_diff_value(locale: Locale, value: &Value) -> String {
    match value {
        Value::Null => I18n::t(locale, "profile", "empty").to_string(),
        Value::Bool(true) => I18n::t(locale, "profile", "yes").to_string(),
        Value::Bool(false) => I18n::t(locale, "profile", "no").to_string(),
        Value::String(s) if s.is_empty() => I18n::t(locale, "profile", "empty").to_string(),
        Value::String(s) => I18n::try_t(locale, "profile", s)
            .unwrap_or(s.as_str())
            .to_string(),
        Value::Number(n) => n.to_string(),
        Value::Array(items) => format!("[{}]", items.len()),
        Value::Object(map) => format!("{{{}}}", map.len()),
    }
}

/// Renders Settings → Profiles.
#[allow(clippy::too_many_arguments)]
pub fn render_profiles_section(
    profiles: &[ConfigurationProfile],
    active_profile_id: Option<Uuid>,
    differences: &[ConfigurationDifference],
    profile_name_input: &Entity<InputState>,
    conflict: bool,
    error_message: Option<&str>,
    busy: bool,
    palette: NeonPalette,
    cb: ProfileSectionCallbacks,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);

    let mut list = div().v_flex().gap(px(8.0));
    for prof in profiles {
        let is_active = active_profile_id == Some(prof.id);
        let id = prof.id;
        list = list.child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .p(px(10.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(if is_active {
                    palette.accent
                } else {
                    palette.border
                })
                .bg(if is_active {
                    palette.selected
                } else {
                    palette.surface
                })
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_panel()
                                .text_color(palette.text)
                                .child(prof.name.clone()),
                        )
                        .when(is_active, |this| {
                            this.child(
                                div()
                                    .text_micro()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(palette.accent)
                                    .text_color(palette.accent_text)
                                    .child(I18n::t(locale, "profile", "active")),
                            )
                        }),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(6.0))
                        .when(!is_active, |this| {
                            let on_activate = cb.on_activate.clone();
                            this.child(
                                ActionButton::new(SharedString::from(format!(
                                    "profile-activate-{id}"
                                )))
                                .label(I18n::t(locale, "profile", "activate"))
                                .disabled(busy)
                                .palette(palette)
                                .on_click(move |_, window, cx| on_activate(id, window, cx)),
                            )
                        })
                        .child({
                            let on_overwrite = cb.on_overwrite.clone();
                            ActionButton::new(SharedString::from(format!("profile-save-{id}")))
                                .icon(ActionIconName::Save)
                                .label(I18n::t(locale, "profile", "overwrite"))
                                .disabled(busy)
                                .palette(palette)
                                .on_click(move |_, window, cx| on_overwrite(id, window, cx))
                        })
                        .child({
                            let on_rename = cb.on_rename.clone();
                            ActionButton::new(SharedString::from(format!("profile-rename-{id}")))
                                .icon(ActionIconName::Edit)
                                .tooltip(I18n::t(locale, "profile", "rename"))
                                .dense_nav()
                                .disabled(busy)
                                .palette(palette)
                                .on_click(move |_, window, cx| on_rename(id, window, cx))
                        })
                        .child({
                            let on_delete = cb.on_delete.clone();
                            ActionButton::new(SharedString::from(format!("profile-delete-{id}")))
                                .icon(ActionIconName::Delete)
                                .tooltip(if is_active {
                                    I18n::t(locale, "profile", "deleteActive")
                                } else {
                                    I18n::t(locale, "profile", "delete")
                                })
                                .danger()
                                .dense_nav()
                                .disabled(busy || is_active)
                                .palette(palette)
                                .on_click(move |_, window, cx| on_delete(id, window, cx))
                        }),
                ),
        );
    }

    // Live field diff table against saved profile snapshot
    let diff_section = if differences.is_empty() {
        div()
            .text_meta()
            .text_color(palette.muted)
            .child(I18n::t(locale, "profile", "noDifferences"))
            .into_any_element()
    } else {
        let panel = div()
            .v_flex()
            .gap(px(4.0))
            .p(px(10.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .pb(px(6.0))
                    .child(
                        div()
                            .text_label()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.text)
                            .child(I18n::format(
                                locale,
                                "profile",
                                "changeCount",
                                &[("count", Param::from(differences.len() as i64))],
                            )),
                    )
                    .child(
                        ActionButton::new("profile-reset-all")
                            .icon(ActionIconName::Reset)
                            .label(I18n::t(locale, "profile", "resetAll"))
                            .disabled(busy)
                            .palette(palette)
                            .on_click({
                                let on_restore = cb.on_restore_all.clone();
                                move |_, window, cx| on_restore(window, cx)
                            }),
                    ),
            );
        let columns = [
            (Fill(180.), I18n::t(locale, "profile", "field")),
            (Fixed(170.), I18n::t(locale, "profile", "saved")),
            (Fixed(170.), I18n::t(locale, "profile", "current")),
        ];
        panel
            .child(table::summary(
                table::Layout::new("settings-profile-differences", cx),
                I18n::t(locale, "profile", "field"),
                palette,
                columns,
                differences.iter().map(|diff| {
                    let field = format_diff_path(locale, &diff.path);
                    let saved = format_diff_value(locale, &diff.saved);
                    let current = format_diff_value(locale, &diff.current);
                    let key = |value: &serde_json::Value, label: &str| {
                        value
                            .as_f64()
                            .map_or_else(|| table::SortKey::text(label), table::SortKey::number)
                    };
                    (
                        [
                            table::SortKey::text(&field),
                            key(&diff.saved, &saved),
                            key(&diff.current, &current),
                        ],
                        [
                            div().min_w_0().child(field),
                            div().min_w_0().text_color(palette.muted).child(saved),
                            div()
                                .min_w_0()
                                .text_color(palette.accent)
                                .font_weight(FontWeight::MEDIUM)
                                .child(current),
                        ],
                    )
                }),
            ))
            .into_any_element()
    };

    div()
        .id("settings-section-profiles")
        .v_flex()
        .gap(px(14.0))
        .when(conflict, |this| {
            let on_reload = cb.on_reload_server.clone();
            let on_create = cb.on_create.clone();
            this.child(
                div()
                    .v_flex()
                    .gap(px(8.0))
                    .child(
                        StatusBanner::new(
                            "profile-conflict-banner",
                            BannerKind::Warning,
                            I18n::t(locale, "profile", "conflict"),
                        )
                        .palette(palette),
                    )
                    .child(
                        div()
                            .h_flex()
                            .gap(px(8.0))
                            .child(
                                ActionButton::new("profile-conflict-reload")
                                    .icon(ActionIconName::Refresh)
                                    .label(I18n::t(locale, "profile", "reloadServer"))
                                    .disabled(busy)
                                    .palette(palette)
                                    .on_click(move |_, window, cx| on_reload(window, cx)),
                            )
                            .child(
                                ActionButton::new("profile-conflict-save-new")
                                    .icon(ActionIconName::Add)
                                    .label(I18n::t(locale, "profile", "saveConflict"))
                                    .primary()
                                    .disabled(busy)
                                    .palette(palette)
                                    .on_click(move |_, window, cx| on_create(window, cx)),
                            ),
                    ),
            )
        })
        .when_some(error_message, |this, err| {
            this.child(
                StatusBanner::new("profile-error-banner", BannerKind::Error, err.to_string())
                    .palette(palette),
            )
        })
        .child(
            div()
                .h_flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(profile_name_input).id("settings-profile-name-input")),
                )
                .child(
                    ActionButton::new("profile-create-button")
                        .icon(ActionIconName::Add)
                        .label(I18n::t(locale, "profile", "create"))
                        .primary()
                        .disabled(busy)
                        .palette(palette)
                        .on_click({
                            let on_create = cb.on_create.clone();
                            move |_, window, cx| on_create(window, cx)
                        }),
                ),
        )
        .child(list)
        .child(
            div()
                .v_flex()
                .gap(px(6.0))
                .pt(px(8.0))
                .border_t_1()
                .border_color(palette.border)
                .child(div().text_panel().text_color(palette.text).child(I18n::t(
                    locale,
                    "profile",
                    "differences",
                )))
                .child(diff_section),
        )
}

#[cfg(test)]
mod switch_tests {
    use super::*;
    use gpui_kit::{AppContext, WindowOptions};
    use neondojo::profiles::ProfileSourceAction;

    #[gpui_kit::test]
    async fn modified_profile_prompts_before_saving_or_discarding(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (window, _) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                crate::configure_app(Default::default(), false, cx);
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| crate::shell::AppShell::new(None, window, cx))
                })
            })
            .unwrap();
        for (answer, expected) in [
            ("Save and switch", Some(true)),
            ("Discard and switch", Some(false)),
            ("Cancel", None),
        ] {
            let pending = cx
                .update_window(window, |_, window, cx| {
                    confirm_profile_switch("Training", window, cx)
                })
                .unwrap();
            assert!(cx.pending_prompt().unwrap().1.contains("Training"));
            cx.simulate_prompt_answer(answer);
            assert_eq!(
                pending
                    .await
                    .map(|action| matches!(action, ProfileSourceAction::SaveCurrent)),
                expected
            );
        }
    }
}
