//! Shared board preview controls (`Initial` / `Arrows` / `Final`) and
//! `BoardReview` keyboard action helper.

use crate::i18n::current_locale;
use crate::keybindings::CTX_BOARD_REVIEW;
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::icons::ActionIconName;
use crate::ui::radio_navigation::navigable_radio;
use gpui_kit::component::radio::{Radio, RadioGroup};
use gpui_kit::{
    App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window, base::StyledExt, div,
    prelude::FluentBuilder, px,
};
use neondojo_board::BoardViewMode;
use neondojo_i18n::{I18n, Locale, Param};
use std::rc::Rc;

type ModeSelectHandler = Rc<dyn Fn(BoardViewMode, &mut Window, &mut App) + 'static>;
type ResetPreviewHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Tracks which move arrows are previewed after checking/revealing an answer.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ArrowComparisonTarget {
    #[default]
    BestPlay,
    YourMove,
}

pub(crate) fn move_preview_radios(
    id: &'static str,
    selected: ArrowComparisonTarget,
    choices: [(ArrowComparisonTarget, &'static str); 2],
    on_change: impl Fn(ArrowComparisonTarget, &mut Window, &mut App) + 'static,
) -> RadioGroup {
    RadioGroup::horizontal(id)
        .flex_none()
        .selected_index(choices.iter().position(|&(target, _)| target == selected))
        .children(choices.map(|(_, label)| label))
        .on_change(move |&index, window, cx| on_change(choices[index].0, window, cx))
}

fn view_mode_label(locale: Locale, mode: BoardViewMode) -> &'static str {
    let key = match mode {
        BoardViewMode::Before => "before",
        BoardViewMode::Arrows => "arrows",
        BoardViewMode::After => "after",
    };
    I18n::t(locale, "board-review", key)
}

pub(crate) fn board_view_radios(
    id: &'static str,
    locale: Locale,
    selected: BoardViewMode,
    show_arrows: bool,
    on_mode: Option<ModeSelectHandler>,
) -> RadioGroup {
    board_view_radios_with_shortcuts(id, locale, selected, show_arrows, false, on_mode)
}

pub(crate) fn board_view_radios_with_shortcuts(
    id: &'static str,
    locale: Locale,
    selected: BoardViewMode,
    show_arrows: bool,
    bracket_shortcuts: bool,
    on_mode: Option<ModeSelectHandler>,
) -> RadioGroup {
    use BoardViewMode::{After, Arrows, Before};
    let modes: &'static [BoardViewMode] = if show_arrows {
        &[Before, Arrows, After]
    } else {
        &[Before, After]
    };
    RadioGroup::horizontal(id)
        .flex_none()
        .selected_index(modes.iter().position(|&mode| mode == selected))
        .children(modes.iter().enumerate().map(|(index, &mode)| {
            let label = view_mode_label(locale, mode);
            let radio = Radio::new(label).label(label);
            let radio = radio.when_some(on_mode.clone(), |radio, handler| {
                navigable_radio(radio, index, modes.len(), move |target, window, cx| {
                    handler(modes[target], window, cx)
                })
            });
            match (mode, bracket_shortcuts) {
                (Before, true) => radio.tooltip(format!("{label} ([)")),
                (Arrows, true) => radio.tooltip(format!("{label} (V / Space)")),
                (After, true) => radio.tooltip(format!("{label} (])")),
                (Before, false) => radio.tooltip(format!("{label} (←)")),
                (After, false) => radio.tooltip(format!("{label} (→)")),
                (Arrows, false) => radio,
            }
        }))
        .when_some(on_mode, |group, handler| {
            group.on_change(move |&index, window, cx| handler(modes[index], window, cx))
        })
}

/// Cycles `Before → Arrows → After → Before`.
pub const fn cycle_preview_mode(mode: BoardViewMode) -> BoardViewMode {
    match mode {
        BoardViewMode::Before => BoardViewMode::Arrows,
        BoardViewMode::Arrows => BoardViewMode::After,
        BoardViewMode::After => BoardViewMode::Before,
    }
}

/// Maps `BoardReview` keyboard arrows (`Left` → `Before`, `Right` → `After`).
pub const fn step_preview_mode(go_final: bool) -> BoardViewMode {
    if go_final {
        BoardViewMode::After
    } else {
        BoardViewMode::Before
    }
}

/// Compact board preview strip (`Initial` / `Arrows` / `Final` + optional Reset
/// preview button + active move status caption).
#[derive(IntoElement)]
pub struct PreviewBoardControls {
    id: ElementId,
    mode: BoardViewMode,
    preview_player: Option<SharedString>,
    preview_move: Option<SharedString>,
    can_reset: bool,
    bracket_shortcuts: bool,
    palette: Option<NeonPalette>,
    on_mode: Option<ModeSelectHandler>,
    on_reset: Option<ResetPreviewHandler>,
}

impl PreviewBoardControls {
    pub fn new(id: impl Into<ElementId>, mode: BoardViewMode) -> Self {
        Self {
            id: id.into(),
            mode,
            preview_player: None,
            preview_move: None,
            can_reset: false,
            bracket_shortcuts: false,
            palette: None,
            on_mode: None,
            on_reset: None,
        }
    }

    pub fn bracket_shortcuts(mut self, enabled: bool) -> Self {
        self.bracket_shortcuts = enabled;
        self
    }

    pub fn preview_summary(
        mut self,
        player: impl Into<SharedString>,
        move_label: impl Into<SharedString>,
    ) -> Self {
        self.preview_player = Some(player.into());
        self.preview_move = Some(move_label.into());
        self
    }

    pub fn can_reset(mut self, can_reset: bool) -> Self {
        self.can_reset = can_reset;
        self
    }

    pub fn palette(mut self, palette: NeonPalette) -> Self {
        self.palette = Some(palette);
        self
    }

    pub fn on_mode(
        mut self,
        handler: impl Fn(BoardViewMode, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_mode = Some(Rc::new(handler));
        self
    }

    pub fn on_reset(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_reset = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for PreviewBoardControls {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = self
            .palette
            .unwrap_or_else(|| NeonTheme::current_palette(cx));

        let modes = board_view_radios_with_shortcuts(
            "preview-mode-nav",
            locale,
            self.mode,
            true,
            self.bracket_shortcuts,
            self.on_mode,
        );
        let summary = match (&self.preview_player, &self.preview_move) {
            (Some(player), Some(mv)) => Some(I18n::format(
                locale,
                "board-review",
                "showing",
                &[
                    ("view", Param::from(view_mode_label(locale, self.mode))),
                    ("player", Param::from(player.as_ref())),
                    ("move", Param::from(mv.as_ref())),
                ],
            )),
            _ => None,
        };

        div()
            .id(self.id)
            .test_support()
            .key_context(CTX_BOARD_REVIEW)
            .h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .w_full()
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(modes)
                    .when(self.can_reset, |this| {
                        let mut btn = ActionButton::new("preview-mode-reset")
                            .icon(ActionIconName::Reset)
                            .tooltip(I18n::t(locale, "board-review", "reset"))
                            .variant(ActionButtonVariant::Ghost)
                            .dense_nav()
                            .palette(p);
                        if let Some(cb) = self.on_reset {
                            btn = btn.on_click(move |event, window, cx| cb(event, window, cx));
                        }
                        this.child(btn)
                    }),
            )
            .when_some(summary, |this, text| {
                this.child(
                    div()
                        .id("preview-summary")
                        .aria_label(text.clone())
                        .test_support()
                        .text_meta()
                        .text_color(p.muted)
                        .child(text),
                )
            })
    }
}
