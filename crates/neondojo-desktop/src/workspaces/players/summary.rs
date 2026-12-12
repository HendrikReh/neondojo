//! Pure domain helpers for the Players workspace:
//! - Match row perspective helpers (opponent name, player side score/result, PR)
//! - Default selection resolver (`choose_initial_selection`, preferring `is_me` virtual profile)

use neondojo::databases::DatabaseMatch;
use neondojo::player_directory::{PlayerRatingPoint, VirtualPlayerProfile};
use std::collections::HashMap;
use uuid::Uuid;

/// Active selection in the Players workspace master-detail view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlayerSelection {
    Real(Uuid),
    Virtual(Uuid),
}

/// Chooses the default initial selection when opening the Players workspace:
/// prefers the virtual profile marked `is_me` ("My player profile"), otherwise
/// falls back to the first virtual profile if any exist, or `None`.
pub fn choose_initial_selection(virtuals: &[VirtualPlayerProfile]) -> Option<PlayerSelection> {
    virtuals
        .iter()
        .find(|vp| vp.is_me)
        .or_else(|| virtuals.first())
        .map(|vp| PlayerSelection::Virtual(vp.id))
}

/// Outcome of a match from the selected player's perspective.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerMatchOutcome {
    Win,
    Loss,
    Draw,
    Unknown,
}

/// Perspective-resolved view of one match row for the selected player.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerMatchView {
    pub opponent_name: String,
    pub opponent_id: Option<Uuid>,
    pub both_sides: bool,
    pub player_score: Option<i32>,
    pub opponent_score: Option<i32>,
    pub outcome: PlayerMatchOutcome,
    pub player_pr: Option<f64>,
    pub opponent_pr: Option<f64>,
}

/// Resolves opponent name, score, outcome, and PR from a `DatabaseMatch`'s `player_sides`.
pub fn resolve_match_perspective(m: &DatabaseMatch) -> PlayerMatchView {
    let sides = m.player_sides.as_deref().unwrap_or(&[]);
    let has_white = sides.contains(&0);
    let has_black = sides.contains(&1);

    if has_white && has_black {
        let avg_pr = match (m.white_pr, m.black_pr) {
            (Some(w), Some(b)) => Some((w + b) / 2.0),
            (Some(w), None) => Some(w),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        return PlayerMatchView {
            opponent_name: format!("{} / {}", m.white, m.black),
            opponent_id: None,
            both_sides: true,
            player_score: m.white_score,
            opponent_score: m.black_score,
            outcome: PlayerMatchOutcome::Unknown,
            player_pr: avg_pr,
            opponent_pr: None,
        };
    }

    let is_black = has_black && !has_white;
    let (opponent_name, player_score, opponent_score, player_pr, opponent_pr) = if is_black {
        (
            m.white.clone(),
            m.black_score,
            m.white_score,
            m.black_pr,
            m.white_pr,
        )
    } else {
        (
            m.black.clone(),
            m.white_score,
            m.black_score,
            m.white_pr,
            m.black_pr,
        )
    };

    let outcome = match m.result_state.as_str() {
        "white_won" => {
            if is_black {
                PlayerMatchOutcome::Loss
            } else {
                PlayerMatchOutcome::Win
            }
        }
        "black_won" => {
            if is_black {
                PlayerMatchOutcome::Win
            } else {
                PlayerMatchOutcome::Loss
            }
        }
        "draw" => PlayerMatchOutcome::Draw,
        _ => match (player_score, opponent_score) {
            (Some(ps), Some(os)) if ps > os => PlayerMatchOutcome::Win,
            (Some(ps), Some(os)) if ps < os => PlayerMatchOutcome::Loss,
            (Some(ps), Some(os)) if ps == os && m.result_state == "completed" => {
                PlayerMatchOutcome::Draw
            }
            _ => PlayerMatchOutcome::Unknown,
        },
    };

    PlayerMatchView {
        opponent_name,
        opponent_id: m.opponent_player_id,
        both_sides: false,
        player_score,
        opponent_score,
        outcome,
        player_pr,
        opponent_pr,
    }
}

/// First alphanumeric word with at least 3 characters used to seed merge search.
pub fn merge_search_seed(display_name: &str) -> String {
    display_name
        .split(|c: char| !c.is_alphanumeric())
        .find(|w| w.chars().count() >= 3)
        .unwrap_or("")
        .to_string()
}

/// Groups rating history points by analysis profile, preserving chronological order
/// within each profile and returning only profiles with at least 2 points.
pub fn rating_histories_by_profile(
    history: &[PlayerRatingPoint],
) -> Vec<(String, Vec<PlayerRatingPoint>)> {
    let mut order: Vec<String> = Vec::new();
    let mut grouped: HashMap<String, Vec<PlayerRatingPoint>> = HashMap::new();
    for pt in history {
        if !grouped.contains_key(&pt.profile) {
            order.push(pt.profile.clone());
        }
        grouped
            .entry(pt.profile.clone())
            .or_default()
            .push(pt.clone());
    }
    order
        .into_iter()
        .filter_map(|profile| {
            let pts = grouped.remove(&profile)?;
            (pts.len() >= 2).then_some((profile, pts))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choose_initial_selection_prefers_is_me_virtual_profile() {
        let other = VirtualPlayerProfile {
            id: Uuid::new_v4(),
            name: "Club".into(),
            is_me: false,
            version: 1,
            member_count: 2,
            match_count: 10,
            rateable_match_count: 10,
            game_count: 50,
        };
        let me = VirtualPlayerProfile {
            id: Uuid::new_v4(),
            name: "Hendrik".into(),
            is_me: true,
            version: 1,
            member_count: 3,
            match_count: 20,
            rateable_match_count: 18,
            game_count: 90,
        };
        assert_eq!(
            choose_initial_selection(&[other.clone(), me.clone()]),
            Some(PlayerSelection::Virtual(me.id))
        );
        assert_eq!(
            choose_initial_selection(std::slice::from_ref(&other)),
            Some(PlayerSelection::Virtual(other.id))
        );
        assert_eq!(choose_initial_selection(&[]), None);
    }

    #[test]
    fn merge_search_seed_picks_first_three_char_alphanumeric_word() {
        assert_eq!(merge_search_seed("H. Reh"), "Reh");
        assert_eq!(merge_search_seed("Alice-BG"), "Alice");
        assert_eq!(merge_search_seed("AB"), "");
    }
}
