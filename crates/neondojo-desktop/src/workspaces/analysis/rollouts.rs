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
    App, Entity, IntoElement, ParentElement, Render, Styled, Window, base::StyledExt,
    component::WindowExt, div, px,
};
use neondojo::{domain_error::DomainError, facade::BackendFacade, model::Position};
use neondojo_i18n::{I18n, Locale};
use neondojo_rules::backgammon::ids::MatchId;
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
    let busy_for_footer = busy.clone();
    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(title)
            .size(ModalSize::ExtraWide)
            .subtitle(subtitle)
            .busy_lock(busy),
        move |_, _| view.clone().into_any_element(),
        Some(move |_: &mut Window, cx: &mut App| {
            let p = crate::theme::NeonTheme::current_palette(cx);
            let locale = crate::i18n::current_locale(cx);
            crate::ui::action_button::ActionButton::new("rollout-dialog-close")
                .label(I18n::t(locale, "library", "close"))
                .disabled(busy_for_footer.is_busy_cx(cx))
                .palette(p)
                .on_click(|_, window, cx| window.close_dialog(cx))
                .into_any_element()
        }),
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

/// Whether `doubler` can still turn the cube in the position's match
/// context. The backend refuses a cube rollout where it cannot, as with a
/// dead cube. A Match ID that does not decode is left for the backend to judge.
pub(super) fn doubling_available(pos: &Position, doubler: usize) -> bool {
    MatchId::decode(&pos.gnubg_match_id)
        .is_none_or(|id| i32::try_from(doubler).is_ok_and(|doubler| id.can_double(doubler)))
}

pub(super) fn cube_context(
    dec: &neondojo::review_decisions::ReviewDecision,
) -> Option<(&Position, usize)> {
    let player = usize::try_from(dec.decision.player)
        .ok()
        .filter(|&p| p <= 1)?;
    let response = matches!(dec.decision.played.as_str(), "take" | "drop" | "pass");
    Some((
        dec.review_position.as_ref()?,
        if response { 1 - player } else { player },
    ))
}

pub(super) fn cube_available(dec: &neondojo::review_decisions::ReviewDecision) -> bool {
    dec.move_id.is_some()
        && cube_context(dec).is_none_or(|(pos, doubler)| doubling_available(pos, doubler))
}

/// The button that opens a cube rollout. `decision` is the decision's
/// position and its doubler where the caller knows them; the button is
/// disabled with a reason where that doubler cannot turn the cube.
pub(super) fn cube_button(
    move_id: Uuid,
    decision: Option<(&Position, usize)>,
    locale: Locale,
) -> ActionButton {
    let blocked = decision.is_some_and(|(pos, doubler)| !doubling_available(pos, doubler));
    let pos = decision.map(|(pos, _)| pos.clone());
    let button = ActionButton::new("rollout-cube")
        .label(label(locale, "cube"))
        .tab_stop()
        .disabled(blocked)
        .on_click(move |_, w, cx| local::open(pos.clone(), Some(move_id), vec![], None, w, cx));
    if blocked {
        button.tooltip(label(locale, "cubeUnavailable"))
    } else {
        button
    }
}
