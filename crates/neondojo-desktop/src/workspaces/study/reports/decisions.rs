//! Resolve archived report decisions without consulting the live match or engine.
use super::review_decision_key;
use neondojo::match_analysis::Decision;
use neondojo::model::Position;
use neondojo::play::{PlayDecision, PlayHistorySnapshots, PlayReview, PlaySession};
use std::collections::{BTreeMap, HashMap};

/// Single human decision entry inside a [`PlaySession`]'s learning review.
#[derive(Debug, Clone)]
pub struct ReviewDecisionEntry<'a> {
    pub key: String,
    pub game_no: i32,
    pub decision: &'a Decision,
}

/// Resolved archived position + history index for a review decision.
#[derive(Debug, Clone)]
pub struct ReviewDecisionPosition {
    pub position: Position,
    pub history_index: usize,
}

/// Extracts all human decisions from `session.review` keyed by `"game_no:decision_no"`.
pub fn human_review_decisions(session: &PlaySession) -> Vec<ReviewDecisionEntry<'_>> {
    let Some(review) = &session.review else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for game in &review.games {
        for decision in &game.decisions {
            if decision.player == session.human_player {
                out.push(ReviewDecisionEntry {
                    key: review_decision_key(game.game_no, decision.decision_no),
                    game_no: game.game_no,
                    decision,
                });
            }
        }
    }
    out
}

/// Resolves native decision ordinals against immutable archived source history.
pub fn build_learning_review_positions(
    review: &PlayReview,
    history: &PlayHistorySnapshots,
) -> BTreeMap<String, ReviewDecisionPosition> {
    // Keep game-local offsets separate from the archive index used by the board.
    let mut games = HashMap::<i32, Vec<_>>::new();
    for event in &history.items {
        games.entry(event.game_no).or_default().push(event);
    }
    let mut result = BTreeMap::new();
    for game in &review.games {
        let Some(events) = games.get(&game.game_no) else {
            continue;
        };
        let checkers: Vec<_> = events
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, event)| event.kind == "checker")
            .collect();
        let mut cursor = 0usize;
        for decision in &game.decisions {
            let key = review_decision_key(game.game_no, decision.decision_no);
            let is_checker = decision.kind == "checker";
            let is_no_double =
                decision.kind == "cube" && decision.played.eq_ignore_ascii_case("no double");
            if is_checker || is_no_double {
                let Some(ordinal) = decision.checker_no.filter(|&o| o >= 1) else {
                    break;
                };
                let Some(&(at, event)) = checkers.get((ordinal - 1) as usize) else {
                    break;
                };
                if at < cursor || event.before.player != decision.player {
                    break;
                }
                if is_checker {
                    let Some([d0, d1]) = decision.dice else {
                        break;
                    };
                    let dice = event.before.dice.as_slice();
                    if dice != [d0, d1] && dice != [d1, d0] {
                        break;
                    }
                    result.insert(
                        key,
                        ReviewDecisionPosition {
                            position: event.before.clone(),
                            history_index: event.index,
                        },
                    );
                    cursor = at + 1;
                } else {
                    let mut pos = event.before.clone();
                    pos.dice.clear();
                    result.insert(
                        key,
                        ReviewDecisionPosition {
                            position: pos,
                            history_index: event.index,
                        },
                    );
                    cursor = at;
                }
            } else if decision.kind == "cube" {
                let Some(&event) = events.get(cursor) else {
                    break;
                };
                if event.kind != "cube"
                    || event.before.player != decision.player
                    || !event.before.notation.eq_ignore_ascii_case(&decision.played)
                {
                    break;
                }
                result.insert(
                    key,
                    ReviewDecisionPosition {
                        position: event.before.clone(),
                        history_index: event.index,
                    },
                );
                cursor += 1;
            } else {
                break;
            }
        }
    }
    result
}

/// Match the first attempted occurrence of each notation in its game, just
/// as the archive did with a linear search. Keep this order when sorting rows.
pub(in crate::workspaces::study) fn review_attempts<'a>(
    session: &'a PlaySession,
    entries: &[ReviewDecisionEntry<'_>],
) -> Vec<Option<&'a PlayDecision>> {
    let mut by_game = HashMap::<i32, HashMap<String, &PlayDecision>>::new();
    for record in &session.decisions {
        if let Some(notation) = &record.notation
            && !record.attempts.is_empty()
        {
            by_game
                .entry(record.game_no)
                .or_default()
                .entry(notation.to_ascii_lowercase())
                .or_insert(record);
        }
    }
    entries
        .iter()
        .map(|entry| {
            by_game
                .get(&entry.game_no)?
                .get(&entry.decision.played.to_ascii_lowercase())
                .copied()
        })
        .collect()
}
