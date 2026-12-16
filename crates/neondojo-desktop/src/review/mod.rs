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

use neondojo::checker_themes::{CheckerTheme, CoachNote};
use neondojo::model::Position;
use neondojo::player_insights::ScoreSituation;
use neondojo_board::BoardPosition;
use neondojo_i18n::{I18n, Locale};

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

/// Maps internal engine identifiers (`"neongammon"`, `"gnubg"`, `"tachiai"`,
/// `"puretd"`) to canonical user-facing names.
pub fn engine_display_name(engine_id: &str) -> &str {
    match engine_id {
        "neongammon" => "NeonGammon",
        "gnubg" => "GNUbg",
        "tachiai" => "TachiAI",
        "tachiai_enhanced" => "TachiAI Enhanced",
        "puretd" => "PureTD",
        other => other,
    }
}

/// Strips raw 64-character SHA-256 model fingerprints (and verbose thread/mode
/// suffixes already shown elsewhere) from visible engine labels while keeping
/// the full raw string available for tooltips and diagnostics.
pub fn clean_engine_label(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let parts: Vec<&str> = trimmed
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() <= 1 {
        return trimmed.to_string();
    }
    let head = parts[0];
    let is_neongammon = head.starts_with("NeonGammon");
    let mut had_model_hash = false;
    let mut kept = Vec::new();
    kept.push(head.to_string());
    for part in &parts[1..] {
        if let Some(rest) = part.strip_prefix("model ") {
            let token = rest.trim();
            if token.len() >= 16 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
                had_model_hash = true;
                continue;
            }
        }
        if part.starts_with("threads ")
            && part["threads ".len()..]
                .trim()
                .bytes()
                .all(|b| b.is_ascii_digit())
        {
            continue;
        }
        if is_neongammon
            && (part.ends_with("ply cubeful") || part.ends_with("ply cubeless"))
            && part
                .split("ply ")
                .next()
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        kept.push((*part).to_string());
    }
    if had_model_hash && head == "NeonGammon 5.0.0" {
        kept[0] = format!("{} (stage11r)", kept[0]);
    }
    kept.join("; ")
}

pub fn checker_theme_label(locale: Locale, theme: CheckerTheme) -> &'static str {
    I18n::t(
        locale,
        "player-insights",
        match theme {
            CheckerTheme::Hitting => "themeHitting",
            CheckerTheme::MakingPoints => "themeMakingPoints",
            CheckerTheme::BackCheckers => "themeBackCheckers",
            CheckerTheme::Safety => "themeSafety",
            CheckerTheme::Flexibility => "themeFlexibility",
            CheckerTheme::Race => "themeRace",
            CheckerTheme::Bearoff => "bearoffTheme",
            CheckerTheme::Other => "themeOther",
        },
    )
}

pub fn coach_note_label(locale: Locale, note: CoachNote) -> &'static str {
    I18n::t(
        locale,
        "player-insights",
        match note {
            CoachNote::MissedHit => "noteMissedHit",
            CoachNote::MissedLooseHit => "noteMissedLooseHit",
            CoachNote::NeedlessHit => "noteNeedlessHit",
            CoachNote::MissedPoint => "noteMissedPoint",
            CoachNote::TooBold => "noteTooBold",
            CoachNote::TooSafe => "noteTooSafe",
            CoachNote::RanTooSoon => "noteRanTooSoon",
            CoachNote::StayedBack => "noteStayedBack",
            CoachNote::BrokeAnchor => "noteBrokeAnchor",
            CoachNote::Stacking => "noteStacking",
            CoachNote::MissedPrime => "noteMissedPrime",
        },
    )
}

pub fn coach_note_advice(locale: Locale, note: CoachNote) -> &'static str {
    I18n::t(
        locale,
        "player-insights",
        match note {
            CoachNote::MissedHit => "adviceMissedHit",
            CoachNote::MissedLooseHit => "adviceMissedLooseHit",
            CoachNote::NeedlessHit => "adviceNeedlessHit",
            CoachNote::MissedPoint => "adviceMissedPoint",
            CoachNote::TooBold => "adviceTooBold",
            CoachNote::TooSafe => "adviceTooSafe",
            CoachNote::RanTooSoon => "adviceRanTooSoon",
            CoachNote::StayedBack => "adviceStayedBack",
            CoachNote::BrokeAnchor => "adviceBrokeAnchor",
            CoachNote::Stacking => "adviceStacking",
            CoachNote::MissedPrime => "adviceMissedPrime",
        },
    )
}

pub fn score_situation_label(locale: Locale, situation: ScoreSituation) -> &'static str {
    I18n::t(
        locale,
        "player-insights",
        match situation {
            ScoreSituation::Money => "scoreMoney",
            ScoreSituation::Dmp => "scoreDmp",
            ScoreSituation::GammonGo => "scoreGammonGo",
            ScoreSituation::GammonSave => "scoreGammonSave",
            ScoreSituation::Trailing => "scoreTrailing",
            ScoreSituation::Even => "scoreEven",
            ScoreSituation::Leading => "scoreLeading",
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_engine_label_strips_raw_sha256_fingerprints() {
        let raw = format!(
            "NeonGammon 5.0.0; model {}; 3ply cubeful; threads 4",
            "a".repeat(64)
        );
        assert_eq!(clean_engine_label(&raw), "NeonGammon 5.0.0 (stage11r)");
        assert_eq!(
            clean_engine_label(&raw.replace("5.0.0", "5.0.0+stage12.1")),
            "NeonGammon 5.0.0+stage12.1"
        );
        assert_eq!(
            clean_engine_label("GNU Backgammon 1.08.003"),
            "GNU Backgammon 1.08.003"
        );
        assert_eq!(
            clean_engine_label("eXtreme Gammon 2.19"),
            "eXtreme Gammon 2.19"
        );
        let unverified = format!(
            "NeonGammon 5.0.0; model {}; 2ply cubeful; threads 2; unverified fingerprint",
            "b".repeat(64)
        );
        assert_eq!(
            clean_engine_label(&unverified),
            "NeonGammon 5.0.0 (stage11r); unverified fingerprint"
        );
    }
}
