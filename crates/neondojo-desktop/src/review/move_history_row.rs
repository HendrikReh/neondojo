//! Reusable move history row.
//!
//! Displays ply number, localized compact notation, player marker, optional
//! player name, dice roll, right-aligned 3-decimal equity loss, and
//! severity badge with detailed provenance tooltip.

use crate::i18n::current_locale;
use crate::review::severity::SeverityStyle;
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use gpui_kit::{
    App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    base::StyledExt, component::tooltip::Tooltip, div, prelude::FluentBuilder, px, rgb,
};
use neondojo::model::MoveSeverity;
use neondojo_i18n::{
    CheckerPositionRef, I18n, format_decimal, format_equity, localize_decision_in_position,
};
use std::rc::Rc;

type RowClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Provenance of a move assessment badge.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum AssessmentSource {
    #[default]
    Engine,
    Imported,
}

/// Evaluation summary rendered on the right edge of a [`MoveHistoryRow`].
#[derive(Debug, Clone)]
pub struct MoveAssessmentBadge {
    pub equity_loss: f64,
    pub severity: MoveSeverity,
    pub source: AssessmentSource,
    pub engine: SharedString,
    pub depth: Option<SharedString>,
}

/// What was saved with a move: small signs for the row, words for its tooltip and name.
pub struct RowMarks {
    pub signs: String,
    pub words: String,
}

/// Dense interactive move list row shared by Analysis, Play history, and Study.
#[derive(IntoElement)]
pub struct MoveHistoryRow {
    id: ElementId,
    ply_label: SharedString,
    /// `0` = White, `1` = Black.
    player: u8,
    player_name: SharedString,
    show_player_name: bool,
    dice: Vec<u8>,
    notation: String,
    board: Option<[i8; 26]>,
    assessment: Option<MoveAssessmentBadge>,
    marks: Option<RowMarks>,
    selected: bool,
    palette: Option<NeonPalette>,
    on_click: Option<RowClickHandler>,
}

impl MoveHistoryRow {
    pub fn new(
        id: impl Into<ElementId>,
        ply_label: impl Into<SharedString>,
        player: u8,
        player_name: impl Into<SharedString>,
        notation: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            ply_label: ply_label.into(),
            player,
            player_name: player_name.into(),
            show_player_name: true,
            dice: Vec::new(),
            notation: notation.into(),
            board: None,
            assessment: None,
            marks: None,
            selected: false,
            palette: None,
            on_click: None,
        }
    }

    pub fn dice(mut self, dice: Vec<u8>) -> Self {
        self.dice = dice;
        self
    }

    pub fn show_player_name(mut self, show_player_name: bool) -> Self {
        self.show_player_name = show_player_name;
        self
    }

    pub fn board_i32(mut self, board: &[i32; 26]) -> Self {
        let mut compact = [0i8; 26];
        for (dst, &src) in compact.iter_mut().zip(board.iter()) {
            *dst = src.clamp(i8::MIN as i32, i8::MAX as i32) as i8;
        }
        self.board = Some(compact);
        self
    }

    pub fn assessment(mut self, assessment: Option<MoveAssessmentBadge>) -> Self {
        self.assessment = assessment;
        self
    }

    /// Small signs for what was saved with this move.
    pub fn marks(mut self, marks: Option<RowMarks>) -> Self {
        self.marks = marks;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn palette(mut self, palette: NeonPalette) -> Self {
        self.palette = Some(palette);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for MoveHistoryRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = self
            .palette
            .unwrap_or_else(|| NeonTheme::current_palette(cx));

        let pos_ref = if let (Some(board), [d1, d2]) = (self.board.as_ref(), self.dice.as_slice()) {
            Some(CheckerPositionRef {
                board,
                player: self.player,
                dice: [*d1, *d2],
            })
        } else {
            None
        };
        let notation = localize_decision_in_position(locale, &self.notation, pos_ref);
        let dice_str = if self.dice.len() >= 2 {
            Some(format!("{}–{}", self.dice[0], self.dice[1]))
        } else {
            None
        };

        let severity_style = self
            .assessment
            .as_ref()
            .map(|a| SeverityStyle::resolve(a.severity, &p));

        let mut assessment_details = match (&self.assessment, &severity_style) {
            (Some(a), Some(style)) => {
                let src_key = match a.source {
                    AssessmentSource::Imported => "imported",
                    AssessmentSource::Engine => "engine",
                };
                let src_label = I18n::t(locale, "analysis-source", src_key);
                let depth = a
                    .depth
                    .as_ref()
                    .map(|d| format!(" · {d}"))
                    .unwrap_or_default();
                let clean_engine = crate::review::clean_engine_label(&a.engine);
                format!(
                    "{} · Δ {} · {} · {}{}",
                    style.label(locale),
                    format_equity(locale, a.equity_loss),
                    src_label,
                    clean_engine,
                    depth
                )
            }
            _ => I18n::t(locale, "app", "matchAnalysis.unavailable").to_string(),
        };
        if let Some(marks) = &self.marks {
            assessment_details.push_str(" · ");
            assessment_details.push_str(&marks.words);
        }
        let dice = dice_str
            .as_ref()
            .map(|dice| format!(" · {dice}"))
            .unwrap_or_default();
        let accessible_name = format!(
            "{} · {notation} · {}{dice} · {assessment_details}",
            self.ply_label, self.player_name,
        );
        let tooltip_text = if self.show_player_name {
            assessment_details
        } else {
            format!("{} · {assessment_details}", self.player_name)
        };

        let dot_fill = if self.player == 0 {
            rgb(0xf6f6f2)
        } else {
            rgb(0x23272e)
        };
        let dot_border = if self.player == 0 {
            p.control_border
        } else {
            p.border_strong
        };

        let player_details = div()
            .h_flex()
            .items_center()
            .gap(px(6.0))
            .text_meta()
            .text_color(p.muted)
            .child(
                div()
                    .w(px(8.0))
                    .h(px(8.0))
                    .rounded_full()
                    .bg(dot_fill)
                    .border_1()
                    .border_color(dot_border)
                    .flex_shrink_0(),
            )
            .when(self.show_player_name, |this| {
                this.child(
                    div()
                        .id("move-history-player-name")
                        .test_support()
                        .truncate()
                        .child(self.player_name),
                )
            })
            .when_some(dice_str, |this, dice| {
                this.when(self.show_player_name, |this| this.child("·"))
                    .child(div().tabular_nums().text_color(p.text).child(dice))
            })
            .children(self.marks.map(|marks| marks.signs));

        let metadata_height = px(16.0);
        let assessment = match (self.assessment, severity_style) {
            (Some(a), Some(style)) => {
                let loss_str = if a.equity_loss > 0.0005 {
                    format!("-{}", format_decimal(locale, a.equity_loss, 3, 3))
                } else {
                    format_decimal(locale, 0.0, 3, 3)
                };
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_table()
                            .when(!self.show_player_name, |el| el.line_height(metadata_height))
                            .tabular_nums()
                            .text_color(if style.is_error() { style.fg } else { p.muted })
                            .child(loss_str),
                    )
                    .when(style.is_error(), |this| {
                        this.child(
                            div()
                                .text_micro()
                                .font_weight(FontWeight::SEMIBOLD)
                                .px(px(6.0))
                                .py(px(if self.show_player_name { 2.0 } else { 1.0 }))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(style.border)
                                .bg(style.bg)
                                .text_color(style.fg)
                                .child(style.label(locale)),
                        )
                    })
                    .into_any_element()
            }
            _ => div()
                .text_meta()
                .text_color(p.muted)
                .flex_shrink_0()
                .child("—")
                .into_any_element(),
        };

        let move_details = div().v_flex().flex_1().min_w(px(0.0)).gap(px(2.0)).child(
            div()
                .text_table()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .truncate()
                .child(notation),
        );
        let (move_details, side_assessment) = if self.show_player_name {
            (move_details.child(player_details), Some(assessment))
        } else {
            (
                move_details.child(
                    div()
                        .h_flex()
                        .h(metadata_height)
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(player_details)
                        .child(assessment),
                ),
                None,
            )
        };

        let row_bg: gpui_kit::Background = if self.selected {
            p.selected_row_bg()
        } else {
            p.surface.into()
        };
        let hover_bg: gpui_kit::Background = if self.selected {
            p.selected_row_bg()
        } else {
            p.surface_alt.into()
        };

        gpui_kit::base::Button::new(self.id)
            .aria_selected(self.selected)
            .accessibility_label(accessible_name)
            .h_flex()
            .items_center()
            .gap(px(10.0))
            .w_full()
            .px(px(10.0))
            // Compact Analysis rows must fit the uniform list's padded slot.
            .when(!self.show_player_name, |row| row.h_full())
            .when(self.show_player_name, |row| row.py(px(6.0)))
            .rounded(px(6.0))
            .border_1()
            .border_color(if self.selected { p.accent } else { p.border })
            .bg(row_bg)
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .focus_visible(move |s| s.border_2().border_color(p.accent))
            .when_some(self.on_click, |this, cb| {
                this.on_click(move |event, window, cx| cb(event, window, cx))
            })
            .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
            .child(
                div()
                    .w(px(30.0))
                    .flex_shrink_0()
                    .text_meta()
                    .tabular_nums()
                    .text_color(p.muted)
                    .child(self.ply_label),
            )
            .child(move_details)
            .children(side_assessment)
    }
}
