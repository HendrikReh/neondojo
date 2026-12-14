//! Mover-relative comparisons. Keep geometric facts separate from engine results.
use super::{Position, practice_board::position_to_board_position};
use crate::{
    app_context::themed_board,
    i18n::current_locale,
    theme::{NeonPalette, NeonTheme, NeonTypographyExt},
    ui::modal::{ModalConfig, ModalSize, open_modal_dialog},
};
use gpui_kit::{
    App, AppContext, IntoElement, ParentElement, Styled, Window, base::StyledExt, div, px,
};
use neondojo::{
    backgammon::local_board,
    move_explanation::{MoveExplanation, PlayFacts},
};
use neondojo_board::{MovePreview, decode_match_context, project_move};
use neondojo_i18n::{I18n, Locale};

fn relative(pos: &Position) -> [i32; 26] {
    local_board(&position_to_board_position(pos, true).board, pos.player)
}

fn changed(a: &[i32; 26], b: &[i32; 26], locale: Locale) -> String {
    let mut points = Vec::new();
    for i in 1..=24 {
        if a[i] != b[i] {
            points.push(i.to_string());
        }
    }
    if a[0] != b[0] || a[25] != b[25] {
        points.push(I18n::t(locale, "position-browser", "barChanged").to_owned());
    }
    let on_board = |board: &[i32; 26]| {
        (
            board.iter().filter(|v| **v > 0).sum::<i32>(),
            board.iter().filter(|v| **v < 0).sum::<i32>(),
        )
    };
    if on_board(a) != on_board(b) {
        points.push(I18n::t(locale, "position-browser", "offChanged").to_owned());
    }
    if points.is_empty() {
        "=".into()
    } else {
        points.join(", ")
    }
}

fn context(pos: &Position, locale: Locale) -> String {
    if pos.gnubg_match_id.is_empty() {
        return I18n::t(locale, "position-browser", "boardOnly").to_owned();
    }
    let c = decode_match_context(&pos.gnubg_match_id);
    let own = usize::from(pos.player == 1);
    let score = if c.length > 0 {
        format!(
            "{}a/{}a{}",
            c.length - c.scores[own],
            c.length - c.scores[1 - own],
            if c.crawford { " C" } else { "" }
        )
    } else {
        I18n::t(locale, "position-editor", "moneyShort").to_owned()
    };
    let owner = match c.owner {
        Some(n) if usize::from(n) == own => "↑",
        Some(_) => "↓",
        None => "◇",
    };
    let cube = if pos.cube_enabled == Some(false) {
        "—".to_owned()
    } else {
        format!("{}{}{}", c.cube, owner, if c.doubled { "?" } else { "" })
    };
    format!("{} · {score} · {cube}", super::dice_label(&pos.dice))
}

pub(super) fn differences(
    left: &Position,
    right: &Position,
    locale: Locale,
    p: NeonPalette,
) -> impl IntoElement {
    let pb = |key| I18n::t(locale, "position-browser", key);
    div()
        .v_flex()
        .gap(px(4.))
        .text_meta()
        .text_color(p.muted)
        .tabular_nums()
        .child(format!(
            "{}  {}",
            pb("pointChanges"),
            changed(&relative(left), &relative(right), locale)
        ))
        .child(format!(
            "{}  {}  →  {}",
            pb("rollScoreCube"),
            context(left, locale),
            context(right, locale)
        ))
}

// A spare that could reach an unmade home point on a single die.
// This is a geometric count, independent of turn legality or strategy.
fn builders(board: &[i32; 26]) -> i32 {
    (2usize..=12)
        .filter(|&i| (i.saturating_sub(6).max(1)..i.min(7)).any(|j| (-1..=1).contains(&board[j])))
        .map(|i| (board[i] - 2).max(0))
        .sum()
}

/// Compute each distinct projection once when the highlighted decision changes.
/// Keep unavailable previews separate so the other move can still be displayed.
#[derive(Default)]
pub(super) struct CheckerPreviews {
    pub played: Option<MovePreview>,
    pub best: Option<MovePreview>,
    pub after: Option<[[i32; 26]; 2]>,
}

impl CheckerPreviews {
    pub(super) fn new(pos: &Position, played: &str, best: &str) -> Self {
        let bp = position_to_board_position(pos, true);
        let project = |notation| match project_move(&bp.board, bp.player, &bp.dice, notation) {
            MovePreview::Unavailable(_) => None,
            result => Some(result),
        };
        let same = played == best;
        let played = project(played);
        let best = if same { played.clone() } else { project(best) };
        let local =
            |preview: &MovePreview| preview.after_board().map(|b| local_board(b, pos.player));
        let after = played
            .as_ref()
            .and_then(local)
            .zip(best.as_ref().and_then(local))
            .filter(|(a, b)| a != b)
            .map(|(a, b)| [a, b]);
        Self {
            played,
            best,
            after,
        }
    }
}

pub(super) fn move_facts(
    ex: &MoveExplanation,
    after: Option<&[[i32; 26]; 2]>,
    locale: Locale,
    p: NeonPalette,
) -> impl IntoElement {
    let pb = |key| I18n::t(locale, "position-browser", key);
    let ds = |key| I18n::t(locale, "decision-search", key);
    let row = |name: &'static str, played: String, best: String, delta: String| {
        div().h_flex().child(div().flex_1().child(name)).children(
            [played, best, delta]
                .into_iter()
                .map(|v| div().w(px(52.)).text_right().child(v)),
        )
    };
    let anchors = |f: &PlayFacts| f.points.iter().filter(|&&n| n >= 19).count() as i32;
    let (a, b) = (&ex.played, &ex.best);
    let mut facts = vec![
        (pb("hitRolls"), a.hitting_rolls, b.hitting_rolls),
        (pb("blotCount"), a.blots.len() as i32, b.blots.len() as i32),
        (
            pb("blockCount"),
            a.points.len() as i32,
            b.points.len() as i32,
        ),
        (pb("longestBlock"), a.longest_prime, b.longest_prime),
        (pb("anchorCount"), anchors(a), anchors(b)),
    ];
    if let Some([a, b]) = after {
        facts.push((pb("builders"), builders(a), builders(b)));
    }
    let mut out = div()
        .v_flex()
        .text_meta()
        .text_color(p.text)
        .tabular_nums()
        .child(row(
            pb("boardFacts"),
            ds("played").into(),
            ds("best").into(),
            "Δ".into(),
        ));
    for (name, x, y) in facts {
        out = out.child(row(
            name,
            x.to_string(),
            y.to_string(),
            format!("{:+}", y - x),
        ));
    }
    if let Some([a, b]) = after {
        out = out.child(format!("{}  {}", pb("pointChanges"), changed(a, b, locale)));
    }
    out
}

pub(super) fn changed_points(left: &[i32; 26], right: &[i32; 26], player: i32) -> [bool; 26] {
    std::array::from_fn(|point| {
        let relative = if player == 0 { point } else { 25 - point };
        left[relative] != right[relative]
    })
}

pub(super) fn compare(left: Position, right: Position, window: &mut Window, cx: &mut App) {
    let locale = current_locale(cx);
    let pb = |key| I18n::t(locale, "position-browser", key);
    let (a, b) = (relative(&left), relative(&right));
    let accent = NeonTheme::current_palette(cx).accent;
    let boards = [
        ("positions-pinned", pb("reference"), &left),
        ("positions-current", pb("currentRow"), &right),
    ]
    .map(|(id, label, pos)| {
        let board = cx.new(|cx| themed_board(id, cx));
        board.update(cx, |v, cx| {
            v.set_position(position_to_board_position(pos, true), cx);
            v.set_show_pip_counts(true, cx);
            v.set_review_points(Some((changed_points(&a, &b, pos.player), accent)), cx);
            v.set_play_number_player(Some(pos.player as u8), cx);
        });
        (
            format!(
                "{label} · {}.{} · {}",
                pos.game_no,
                pos.ply,
                context(pos, locale)
            ),
            board,
        )
    });
    let height = super::board_height(440., window);
    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(pb("compare")).size(ModalSize::ExtraWide),
        move |_, cx| {
            let p = NeonTheme::current_palette(cx);
            div()
                .v_flex()
                .gap(px(12.))
                .text_color(p.text)
                .child(
                    div()
                        .h_flex()
                        .gap(px(12.))
                        .children(boards.iter().map(|(label, board)| {
                            div()
                                .v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(label.clone())
                                .child(div().h(height).child(board.clone()))
                        })),
                )
                .child(differences(&left, &right, locale, p))
                .child(div().text_meta().text_color(p.muted).child(I18n::t(
                    locale,
                    "position-browser",
                    "cubeLegend",
                )))
                .into_any_element()
        },
        None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changed_points_and_bars_follow_the_mover() {
        let mut a = [0; 26];
        a[25] = 1;
        a[3] = -1;
        let mut b = [0; 26];
        b[3] = 1;
        b[0] = -1;
        let white = changed_points(&a, &b, 0);
        let black = changed_points(&a, &b, 1);
        assert!(white[0] && white[25] && white[3] && !white[22]);
        assert!(black[0] && black[25] && black[22] && !black[3]);
        assert_eq!(changed(&a, &b, Locale::En), "3, Bar");
        assert_eq!(changed(&a, &a, Locale::De), "=");
    }
    #[test]
    fn builders_count_only_spares_that_can_reach_an_open_home_point() {
        let mut board = [0; 26];
        board[12] = 4;
        board[13] = 5;
        assert_eq!(builders(&board), 2);
        board[6] = -2;
        assert_eq!(builders(&board), 0);
    }
}
