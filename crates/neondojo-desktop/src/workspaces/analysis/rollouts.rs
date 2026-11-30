//! Targeted rollouts are supplementary evidence bound to the decision that opened the dialog.
mod imported;
mod local;
mod results;

use super::state::ActionCb;
use crate::{
    app_context::DesktopAppContext,
    i18n::format_domain_error,
    theme::NeonTypographyExt,
    ui::{
        action_button::ActionButton,
        modal::{ModalBusyLock, ModalConfig, ModalSize, open_modal_dialog},
    },
};
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ParentElement, Render, Styled, Window, base::StyledExt,
    div, px,
};
use neondojo::{domain_error::DomainError, facade::BackendFacade, model::Position};
use neondojo_i18n::{I18n, Locale};
use uuid::Uuid;

fn label(locale: Locale, key: &'static str) -> &'static str {
    I18n::t(locale, "rollouts", key)
}

fn field(locale: Locale, key: &'static str, value: impl std::fmt::Display) -> String {
    format!("{} · {value}", label(locale, key))
}

fn facade(cx: &App) -> Option<BackendFacade> {
    cx.try_global::<DesktopAppContext>()
        .and_then(|ctx| ctx.facade())
}

fn read_result<T>(
    result: Result<Result<T, DomainError>, tokio::task::JoinError>,
    locale: Locale,
) -> Result<T, String> {
    result
        .map_err(|err| err.to_string())?
        .map_err(|err| format_domain_error(locale, &err))
}

fn show_dialog<T: Render>(
    view: Entity<T>,
    title: &'static str,
    subtitle: String,
    window: &mut Window,
    cx: &mut App,
) {
    show_dialog_with_busy(
        view,
        title,
        subtitle,
        ModalBusyLock::new_entity(false, cx),
        window,
        cx,
    );
}

fn show_dialog_with_busy<T: Render>(
    view: Entity<T>,
    title: &'static str,
    subtitle: String,
    busy: ModalBusyLock,
    window: &mut Window,
    cx: &mut App,
) {
    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(title)
            .size(ModalSize::Wide)
            .subtitle(subtitle)
            .busy_lock(busy),
        move |_, _| view.clone().into_any_element(),
        None::<fn(&mut Window, &mut App) -> AnyElement>,
        None,
    );
}

fn rows(values: impl IntoIterator<Item = String>) -> impl IntoElement {
    div()
        .v_flex()
        .gap(px(3.))
        .text_table()
        .children(values.into_iter().map(|s| div().child(s)))
}

pub(super) fn imported_button(
    id: Uuid,
    slot: Option<u8>,
    subtitle: String,
    locale: Locale,
) -> ActionButton {
    ActionButton::new(("imported-rollout", usize::from(slot.unwrap_or(0))))
        .label(label(locale, "details"))
        .tab_stop()
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            imported::open(id, slot, subtitle.clone(), window, cx);
        })
}

pub(super) fn open_checker(
    pos: Position,
    ranked: Vec<String>,
    preview: ActionCb<String>,
    window: &mut Window,
    cx: &mut App,
) {
    local::open(Some(pos), None, ranked, Some(preview), window, cx);
}

pub(super) fn open_cube(move_id: Uuid, pos: Option<Position>, window: &mut Window, cx: &mut App) {
    local::open(pos, Some(move_id), vec![], None, window, cx);
}

pub(super) fn checker_button(
    pos: &Position,
    ranked: Vec<String>,
    preview: ActionCb<String>,
    locale: Locale,
) -> ActionButton {
    let pos = pos.clone();
    ActionButton::new("rollout-checker")
        .label(label(locale, "checker"))
        .tab_stop()
        .on_click(move |_, w, cx| {
            local::open(
                Some(pos.clone()),
                None,
                ranked.clone(),
                Some(preview.clone()),
                w,
                cx,
            )
        })
}

pub(super) fn cube_button(move_id: Uuid, pos: Option<&Position>, locale: Locale) -> ActionButton {
    let pos = pos.cloned();
    ActionButton::new("rollout-cube")
        .label(label(locale, "cube"))
        .tab_stop()
        .on_click(move |_, w, cx| local::open(pos.clone(), Some(move_id), vec![], None, w, cx))
}
