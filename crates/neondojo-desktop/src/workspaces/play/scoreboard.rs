//! Match scoreboard in the Live Play side column.
//!
//! Shows both scores on large flip-style tiles around the match length, the
//! points each player still needs to win, the game number, and whether the
//! current (or, between games, the next) game is the Crawford game.

use crate::theme::{FONT_SIZE_DIALOG, NeonPalette, NeonTypographyExt};
use gpui_kit::{
    AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderImage,
    StatefulInteractiveElement, Styled, TestSupportExt, base::StyledExt, div, img,
    prelude::FluentBuilder, px, rgb,
};
use neondojo::play::PlaySession;
use neondojo_board::decode_match_context;
use neondojo_i18n::{I18n, Locale, Param, format_int};
use std::sync::Arc;

/// Crawford status shown under the scoreboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrawfordStage {
    None,
    Crawford,
    PostCrawford,
}

/// Score state shown by the scoreboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchScore {
    /// Points won by White (`0`) and Black (`1`).
    pub scores: [i32; 2],
    /// Points needed to win the match; `0` in a money session.
    pub length: i32,
    pub game_no: i32,
    pub crawford: CrawfordStage,
}

impl MatchScore {
    pub fn from_session(session: &PlaySession) -> Self {
        let mut score = Self {
            scores: session.scores,
            length: session.match_length.max(0),
            game_no: session.game_no,
            crawford: CrawfordStage::None,
        };
        if let (Some(away_0), Some(away_1)) = (score.away(0), score.away(1)) {
            let away = [away_0, away_1];
            // Between games the Match ID already carries the next game's
            // Crawford flag.
            score.crawford = if away.contains(&0) {
                CrawfordStage::None
            } else if decode_match_context(&session.position.gnubg_match_id).crawford {
                CrawfordStage::Crawford
            } else if score.length > 1 && away.contains(&1) {
                CrawfordStage::PostCrawford
            } else {
                CrawfordStage::None
            };
        }
        score
    }

    /// Points `player` still needs to win the match; `None` in a money session.
    pub fn away(&self, player: usize) -> Option<i32> {
        (self.length > 0).then(|| (self.length - self.scores[player]).max(0))
    }
}

/// How one player is identified on the scoreboard.
pub struct ScoreboardPlayer {
    pub name: String,
    pub sprite: Option<Arc<RenderImage>>,
    pub checker_color: u32,
}

const SCORE_TILE_WIDTH: f32 = 62.0;
const SCORE_TILE_HEIGHT: f32 = 54.0;
const LENGTH_TILE_WIDTH: f32 = 50.0;
const LENGTH_TILE_HEIGHT: f32 = 38.0;
const CHECKER_SIZE: f32 = 16.0;
const CAPTION_HEIGHT: f32 = 16.0;

/// Text under a score tile: the points still needed, or that the match is won.
pub(super) fn away_caption(locale: Locale, away: i32) -> String {
    if away == 0 {
        I18n::t(locale, "play", "scoreboardWon").to_string()
    } else {
        I18n::format(
            locale,
            "play",
            "scoreboardAway",
            &[("count", Param::from(away))],
        )
    }
}

fn game_caption(locale: Locale, game_no: i32) -> String {
    format!(
        "{} {}",
        I18n::t(locale, "play", "game"),
        format_int(locale, i64::from(game_no))
    )
}

fn crawford_caption(locale: Locale, stage: CrawfordStage) -> Option<&'static str> {
    match stage {
        CrawfordStage::None => None,
        CrawfordStage::Crawford => Some(I18n::t(locale, "cube-context", "crawford")),
        CrawfordStage::PostCrawford => Some(I18n::t(locale, "cube-context", "postCrawford")),
    }
}

/// Spoken summary, e.g. `Match to 7 points. Alice 2, needs 5. GNUbg 4,
/// needs 3. Game 3. Crawford game`.
pub fn scoreboard_label(
    locale: Locale,
    score: &MatchScore,
    sides: [usize; 2],
    names: [&str; 2],
) -> String {
    let mut parts = Vec::with_capacity(5);
    parts.push(if score.length > 0 {
        I18n::format(
            locale,
            "play-resign",
            "target",
            &[("points", Param::from(score.length))],
        )
    } else {
        I18n::t(locale, "app", "common.moneyGame").to_string()
    });
    for (player, name) in sides.into_iter().zip(names) {
        let points = format_int(locale, i64::from(score.scores[player]));
        parts.push(match score.away(player) {
            Some(away) => format!("{name} {points}, {}", away_caption(locale, away)),
            None => format!("{name} {points}"),
        });
    }
    parts.push(game_caption(locale, score.game_no));
    if let Some(stage) = crawford_caption(locale, score.crawford) {
        parts.push(stage.to_string());
    }
    parts.join(". ")
}

/// A flip-card style number tile in the theme's inverted colors.
fn flip_tile(
    id: &'static str,
    value: String,
    width: f32,
    height: f32,
    large: bool,
    p: NeonPalette,
) -> AnyElement {
    // Three-digit money scores fall back to the smaller size to fit the tile.
    let compact = !large || value.chars().count() > 2;
    div()
        .id(id)
        .test_support()
        .relative()
        .w(px(width))
        .h(px(height))
        .flex_shrink_0()
        .h_flex()
        .items_center()
        .justify_center()
        .rounded(px(6.0))
        .bg(p.text)
        .text_color(p.surface)
        .map(|tile| {
            if compact {
                tile.text_size(px(FONT_SIZE_DIALOG))
                    .line_height(px(FONT_SIZE_DIALOG))
                    .font_weight(FontWeight::BOLD)
                    .tabular_nums()
            } else {
                tile.text_scoreboard()
            }
        })
        .child(value)
        // The seam between the two flaps of a flip card.
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(height / 2.0 - 0.5))
                .h(px(1.0))
                .bg(p.surface.opacity(0.4)),
        )
        .into_any_element()
}

fn checker_token(player: &ScoreboardPlayer, p: NeonPalette) -> AnyElement {
    match player.sprite.clone() {
        Some(sprite) => div()
            .w(px(CHECKER_SIZE))
            .h(px(CHECKER_SIZE))
            .flex_shrink_0()
            .child(img(sprite).size_full())
            .into_any_element(),
        None => div()
            .w(px(CHECKER_SIZE))
            .h(px(CHECKER_SIZE))
            .flex_shrink_0()
            .rounded_full()
            .bg(rgb(player.checker_color))
            .border_1()
            .border_color(p.border_strong)
            .into_any_element(),
    }
}

fn score_column(
    id: &'static str,
    score: &MatchScore,
    side: usize,
    player: &ScoreboardPlayer,
    locale: Locale,
    p: NeonPalette,
) -> AnyElement {
    let points = format_int(locale, i64::from(score.scores[side]));
    let caption = score.away(side).map(|away| away_caption(locale, away));
    let won = score.away(side) == Some(0);
    div()
        .v_flex()
        .w(px(SCORE_TILE_WIDTH))
        .flex_shrink_0()
        .items_center()
        .gap(px(4.0))
        .child(checker_token(player, p))
        .child(flip_tile(
            id,
            points,
            SCORE_TILE_WIDTH,
            SCORE_TILE_HEIGHT,
            true,
            p,
        ))
        .child(
            div()
                .h(px(CAPTION_HEIGHT))
                .max_w(px(SCORE_TILE_WIDTH))
                .truncate()
                .text_meta()
                .tabular_nums()
                .text_color(if won { p.success_text } else { p.muted })
                .when(won, |this| this.font_weight(FontWeight::SEMIBOLD))
                .when_some(caption, |this, caption| this.child(caption)),
        )
        .into_any_element()
}

/// Renders the scoreboard: `left` player's score, the match length, and the
/// other player's score, with the game number and Crawford status.
pub fn render_scoreboard(
    score: &MatchScore,
    left: usize,
    players: [ScoreboardPlayer; 2],
    locale: Locale,
    p: NeonPalette,
) -> AnyElement {
    let right = 1 - left;
    let label = scoreboard_label(
        locale,
        score,
        [left, right],
        [players[left].name.as_str(), players[right].name.as_str()],
    );
    let heading = if score.length > 0 {
        I18n::t(locale, "play", "scoreboardMatchTo")
    } else {
        I18n::t(locale, "app", "common.moneyGame")
    };
    let center = div()
        .v_flex()
        .flex_1()
        .min_w(px(0.0))
        .items_center()
        .gap(px(4.0))
        .child(
            div()
                .w_full()
                .text_center()
                .text_meta()
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.muted)
                .child(heading),
        )
        .when(score.length > 0, |this| {
            this.child(flip_tile(
                "play-scoreboard-length",
                format_int(locale, i64::from(score.length)),
                LENGTH_TILE_WIDTH,
                LENGTH_TILE_HEIGHT,
                false,
                p,
            ))
        })
        .child(
            div()
                .w_full()
                .text_center()
                .text_meta()
                .tabular_nums()
                .text_color(p.muted)
                .child(game_caption(locale, score.game_no)),
        );
    let crawford = crawford_caption(locale, score.crawford);

    div()
        .id("play-scoreboard")
        .test_support()
        .aria_label(label)
        .v_flex()
        .w_full()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.0))
        .px(px(8.0))
        .py(px(10.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(p.border_strong)
        .bg(p.surface)
        .child(
            div()
                .h_flex()
                .w_full()
                .items_center()
                .gap(px(4.0))
                .child(score_column(
                    "play-scoreboard-human",
                    score,
                    left,
                    &players[left],
                    locale,
                    p,
                ))
                .child(center)
                .child(score_column(
                    "play-scoreboard-opponent",
                    score,
                    right,
                    &players[right],
                    locale,
                    p,
                )),
        )
        .when_some(crawford, |this, stage| {
            this.child(
                div()
                    .id("play-scoreboard-crawford")
                    .test_support()
                    .px(px(8.0))
                    .py(px(1.0))
                    .rounded(px(999.0))
                    .border_1()
                    .border_color(p.warning_border)
                    .bg(p.warning_bg)
                    .text_micro()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.warning_text)
                    .child(stage),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspaces::play::tests::make_session;
    use neondojo::play::{PlayMode, PlayPhase};
    use neondojo_rules::backgammon::ids::match_id;

    fn session_at(length: i32, scores: [i32; 2], crawford: bool) -> PlaySession {
        let mut session = make_session(PlayPhase::Roll, PlayMode::Coach);
        session.match_length = length;
        session.scores = scores;
        session.game_no = 4;
        session.position.gnubg_match_id =
            match_id(length, scores, 1, -1, crawford, length == 0, 0, [0, 0]);
        session
    }

    #[test]
    fn points_needed_count_down_to_the_match_length() {
        let score = MatchScore::from_session(&session_at(7, [2, 4], false));
        assert_eq!(score.away(0), Some(5));
        assert_eq!(score.away(1), Some(3));
        assert_eq!(score.crawford, CrawfordStage::None);
    }

    #[test]
    fn crawford_follows_the_match_id_and_then_turns_post_crawford() {
        let crawford = MatchScore::from_session(&session_at(7, [6, 3], true));
        assert_eq!(crawford.crawford, CrawfordStage::Crawford);
        let post = MatchScore::from_session(&session_at(7, [6, 4], false));
        assert_eq!(post.crawford, CrawfordStage::PostCrawford);
        // Double match point after the Crawford game is still post-Crawford.
        let dmp = MatchScore::from_session(&session_at(7, [6, 6], false));
        assert_eq!(dmp.crawford, CrawfordStage::PostCrawford);
    }

    #[test]
    fn one_point_matches_and_finished_matches_have_no_crawford_stage() {
        let one_point = MatchScore::from_session(&session_at(1, [0, 0], false));
        assert_eq!(one_point.away(0), Some(1));
        assert_eq!(one_point.crawford, CrawfordStage::None);
        let won = MatchScore::from_session(&session_at(7, [8, 6], false));
        assert_eq!(
            won.away(0),
            Some(0),
            "a gammon past the length still reads 0"
        );
        assert_eq!(won.crawford, CrawfordStage::None);
    }

    #[test]
    fn money_sessions_show_points_without_a_target() {
        let money = MatchScore::from_session(&session_at(0, [3, 12], false));
        assert_eq!(money.away(0), None);
        assert_eq!(money.crawford, CrawfordStage::None);
        assert_eq!(
            scoreboard_label(Locale::En, &money, [0, 1], ["Alice", "Bob"]),
            "Money game. Alice 3. Bob 12. Game 4"
        );
    }

    #[test]
    fn label_reads_the_target_scores_and_points_needed() {
        let score = MatchScore::from_session(&session_at(7, [6, 3], true));
        assert_eq!(
            scoreboard_label(Locale::En, &score, [0, 1], ["Alice", "Bob"]),
            "Match to 7 points. Alice 6, needs 1. Bob 3, needs 4. Game 4. Crawford game"
        );
        assert_eq!(
            scoreboard_label(Locale::De, &score, [1, 0], ["Alice", "Bob"]),
            "Match bis 7 Punkte. Alice 3, noch 4. Bob 6, noch 1. Spiel 4. Crawford-Spiel"
        );
    }
}
