//! Shared backgammon review primitives sitting strictly below all workspaces.
//!
//! Consumed by Analysis, Playing review, Saved Positions, and Study without any
//! cross-workspace dependencies.

pub mod checker_turn;
pub mod cube_details;
pub mod move_explanation;
pub mod move_history_row;
pub mod preview_controls;
pub mod severity;

use neondojo::model::Position;
use neondojo_board::BoardPosition;

/// Converts a backend [`Position`] into a [`BoardPosition`] for [`neondojo_board::BoardView`].
pub fn position_to_board_position(pos: &Position) -> BoardPosition {
    position_to_board_position_with_options(pos, false)
}

/// Converts a backend [`Position`] into a [`BoardPosition`], optionally stripping
/// `notation` (used in practice exercises so the answer is hidden before reveal).
pub fn position_to_board_position_with_options(
    pos: &Position,
    hide_notation: bool,
) -> BoardPosition {
    let mut board = [0i32; 26];
    for (slot, value) in board.iter_mut().zip(pos.board.iter().copied()) {
        *slot = value;
    }
    BoardPosition {
        board,
        player: u8::try_from(pos.player).unwrap_or(0).min(1),
        dice: pos
            .dice
            .iter()
            .filter_map(|&d| u8::try_from(d).ok().filter(|&v| (1..=6).contains(&v)))
            .collect(),
        gnubg_match_id: pos.gnubg_match_id.clone(),
        notation: if hide_notation {
            String::new()
        } else {
            pos.notation.clone()
        },
    }
}

/// Maps internal engine identifiers (`"bgsage"`, `"neongammon"`, `"gnubg"`,
/// `"tachiai"`, `"puretd"`) to canonical user-facing names.
pub fn engine_display_name(engine_id: &str) -> &str {
    match engine_id {
        "bgsage" => "NeonGammon",
        "neongammon" => "NeonGammon (native)",
        "gnubg" => "GNUbg",
        "tachiai" => "TachiAI",
        "puretd" => "PureTD",
        other => other,
    }
}
