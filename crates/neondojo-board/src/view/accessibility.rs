use super::{BoardEvent, BoardView, borne_off_counts, relative_point};
use crate::geometry::DecodedMatchContext;
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, WeakEntity,
    component::{
        Disableable, Sizable,
        button::Button,
        menu::{DropdownMenu, PopupMenuItem},
    },
};
use neondojo_i18n::{I18n, Locale};

fn point_name(locale: Locale, point: i32, perspective: u8) -> String {
    match point {
        0 | 25 => I18n::t(locale, "play", "bar").into(),
        1..=24 => relative_point(point, perspective).to_string(),
        _ => I18n::t(locale, "app", "board.off").into(),
    }
}

impl BoardView {
    /// Describe the settled position in the same numbering as the painted board.
    pub(super) fn board_description(
        &self,
        board: &[i32; 26],
        dice: &[u8],
        number_player: u8,
        context: &DecodedMatchContext,
        cube_value: i32,
        cube_pending: bool,
    ) -> String {
        let locale = self.labels.locale;
        let colors = [
            I18n::t(locale, "app", "common.white"),
            I18n::t(locale, "app", "common.black"),
        ];
        let none = I18n::t(locale, "app", "board.noDice");
        let opening = self
            .interaction
            .as_ref()
            .and_then(|i| i.dice.as_ref())
            .and_then(|d| d.opening);
        let turn = if let Some(faces) = opening {
            let [white, black] =
                faces.map(|face| face.map_or_else(|| none.to_owned(), |n| n.to_string()));
            format!(
                "{}. {} {white}, {} {black}.",
                I18n::t(locale, "play", "opening_roll"),
                colors[0],
                colors[1]
            )
        } else {
            let dice_text = if dice.is_empty() {
                none.into()
            } else {
                dice.iter()
                    .map(u8::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            I18n::format(
                locale,
                "app",
                "board.turnSummary",
                &[
                    (
                        "player",
                        colors[usize::from(self.position.player.min(1))].into(),
                    ),
                    ("dice", dice_text.into()),
                ],
            )
        };
        let cube = if cube_pending {
            I18n::format(
                locale,
                "app",
                "board.offeredCube",
                &[("value", cube_value.into())],
            )
        } else {
            let owner = context
                .owner
                .map_or(I18n::t(locale, "app", "board.centered"), |p| {
                    colors[usize::from(p)]
                });
            I18n::format(
                locale,
                "app",
                "board.cube",
                &[("value", cube_value.into()), ("owner", owner.into())],
            )
        };
        let off = borne_off_counts(board);
        let mut summary = format!("{turn} {cube}.");
        for (player, color) in colors.iter().enumerate() {
            let mut points = Vec::new();
            for n in 1..=24 {
                let count = board[relative_point(n, number_player) as usize];
                if (player == 0 && count > 0) || (player == 1 && count < 0) {
                    points.push(format!("{n} × {}", count.abs()));
                }
            }
            let side = I18n::format(
                locale,
                "app",
                "board.sideSummary",
                &[
                    ("color", (*color).into()),
                    ("score", context.scores[player].into()),
                    (
                        "points",
                        if points.is_empty() {
                            "—".into()
                        } else {
                            points.join(", ").into()
                        },
                    ),
                    ("bar", board[if player == 0 { 25 } else { 0 }].abs().into()),
                    ("off", off[player].into()),
                ],
            );
            summary.push(' ');
            summary.push_str(&side);
        }
        summary
    }

    /// Keep the trigger the same size during checker flights. Read choices when
    /// opening the menu and recheck the selected step against the live position.
    /// Renders the checker move chooser of `board` for a host that hides it
    /// below the canvas with [`BoardView::set_show_move_chooser`].
    pub fn move_chooser_for(board: &Entity<BoardView>, cx: &App) -> Option<AnyElement> {
        board.read(cx).move_chooser(board.downgrade())
    }

    pub(super) fn move_chooser(&self, board: WeakEntity<BoardView>) -> Option<AnyElement> {
        let interaction = self.interaction.as_ref()?;
        let number_player = self
            .play_orientation
            .map_or(self.position.player, |o| o.human);
        let locale = self.labels.locale;
        let button = Button::new("board-move-chooser")
            .small()
            .label(I18n::t(locale, "app", "board.chooseMove"))
            .dropdown_caret(true);
        if interaction.checker_moves.is_empty() {
            return Some(button.disabled(true).into_any_element());
        }
        Some(
            button
                .dropdown_menu(move |mut menu, _, cx| {
                    let Some(entity) = board.upgrade() else {
                        return menu;
                    };
                    let Some(interaction) = &entity.read(cx).interaction else {
                        return menu;
                    };
                    for (&src, &dest) in &interaction.checker_moves {
                        let from = point_name(locale, src, number_player);
                        let to = point_name(locale, dest, number_player);
                        let name = I18n::format(
                            locale,
                            "app",
                            "board.moveStep",
                            &[("from", from.into()), ("to", to.into())],
                        );
                        let target = board.clone();
                        menu = menu.item(PopupMenuItem::new(name).on_click(move |_, _, cx| {
                            let _ = target.update(cx, |board, cx| {
                                if board
                                    .interaction
                                    .as_ref()
                                    .and_then(|i| i.checker_moves.get(&src))
                                    == Some(&dest)
                                {
                                    cx.emit(BoardEvent::PointClicked(src));
                                }
                            });
                        }));
                    }
                    if interaction.dice.as_ref().is_some_and(|d| d.can_swap) {
                        let target = board.clone();
                        menu = menu.item(
                            PopupMenuItem::new(I18n::t(locale, "play", "swapDice")).on_click(
                                move |_, _, cx| {
                                    let _ = target.update(cx, |board, cx| {
                                        if board
                                            .interaction
                                            .as_ref()
                                            .and_then(|i| i.dice.as_ref())
                                            .is_some_and(|d| d.can_swap)
                                        {
                                            cx.emit(BoardEvent::DiceClicked);
                                        }
                                    });
                                },
                            ),
                        );
                    }
                    menu
                })
                .into_any_element(),
        )
    }
}
