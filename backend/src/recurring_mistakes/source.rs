//! Bounded source selection and exact SGF decision reconstruction.
use super::{MistakePracticeQuestion, MistakeReference, MistakeSource};
use crate::domain_error::DomainResult;
use crate::{
    backgammon::ids,
    game_plan::{self, GamePlan},
    match_analysis::Decision,
    model::Position,
};
use std::collections::HashMap;
use uuid::Uuid;
pub(super) const MAX_GAMES: usize = 5_000;
pub(super) const MAX_DECISIONS: usize = 200_000;
pub(super) const MAX_SOURCE_BYTES: i64 = 64 * 1024 * 1024;
pub(crate) const TOO_BROAD: &str =
    "Too many analyzed decisions or source games; choose a database to narrow this request";

pub(crate) fn evaluated(d: &Decision) -> bool {
    crate::match_analysis::evaluated_equities(d).is_some()
}
pub(crate) struct SourceDecision {
    pub(crate) question: MistakePracticeQuestion,
    pub(crate) decision: Decision,
    pub(crate) plan: GamePlan,
    pub(crate) original_match_state: Option<String>,
}
impl SourceDecision {
    /// `players` holds the lowercase names of one player's profile.
    pub(crate) fn in_scope(&self, players: &[String], plan: Option<GamePlan>) -> bool {
        players.contains(
            &self.question.players[self.decision.player as usize]
                .trim()
                .to_lowercase(),
        ) && plan.is_none_or(|p| p == self.plan)
    }

    pub(crate) fn meets_loss_threshold(&self, loss: f64) -> bool {
        self.decision.equity_loss >= loss && self.decision.equity_loss > 0.0
    }
}
pub(super) struct Game {
    pub(super) job_id: Uuid,
    pub(super) match_id: Uuid,
    pub(super) game_no: i32,
    pub(super) plies: i32,
    pub(super) engine: String,
    pub(super) sgf: String,
    pub(super) white: String,
    pub(super) black: String,
}
pub(super) struct Row {
    pub(super) job_id: Uuid,
    pub(super) game_no: i32,
    pub(super) decision_no: i32,
    pub(super) position_uuid: Option<Uuid>,
    pub(super) player: i32,
    pub(super) kind: String,
    pub(super) equity_loss: f64,
    pub(super) data: serde_json::Value,
}
// Pick a job for the entire game, including when its best saved decisions are
// unavailable. A lower-depth job must never fill holes or replace smaller losses.

pub(super) struct SavedDecisions {
    pub(super) games: Vec<Game>,
    pub(super) rows: Vec<Row>,
    pub(super) imported: super::imported::Imported,
}

impl SavedDecisions {
    pub(super) async fn project(self) -> DomainResult<Vec<SourceDecision>> {
        tokio::task::spawn_blocking(move || {
            let mut output = reconstruct(self.games, self.rows)?;
            output.extend(super::imported::reconstruct(self.imported));
            Ok(output)
        })
        .await
        .map_err(anyhow::Error::from)?
    }
}

pub(super) fn reconstruct(games: Vec<Game>, rows: Vec<Row>) -> DomainResult<Vec<SourceDecision>> {
    let mut by_game = HashMap::<(Uuid, i32), Vec<Row>>::new();
    for row in rows {
        by_game
            .entry((row.job_id, row.game_no))
            .or_default()
            .push(row);
    }
    let mut contexts = HashMap::new();
    let mut output = vec![];
    for game in games {
        if let std::collections::hash_map::Entry::Vacant(entry) = contexts.entry(game.match_id) {
            entry.insert(
                crate::import::sgf::parse_sgf_with_context(&game.sgf)
                    .ok()
                    .map(|(_, c)| c),
            );
        }
        let Some(context) = contexts
            .get(&game.match_id)
            .and_then(Option::as_ref)
            .and_then(|c| {
                usize::try_from(game.game_no - 1)
                    .ok()
                    .and_then(|n| c.get(n))
            })
        else {
            continue;
        };
        let mut action = 0;
        let mut game_output = vec![];
        let mut valid = true;
        for (index, row) in by_game
            .remove(&(game.job_id, game.game_no))
            .unwrap_or_default()
            .into_iter()
            .enumerate()
        {
            // A missing or malformed row cannot shift later questions to a wrong board.
            if row.decision_no != index as i32 + 1 {
                valid = false;
                break;
            }
            let Some((position_id, match_state_id)) = context.decision_ids.get(action) else {
                valid = false;
                break;
            };
            if row.data.get("played").and_then(|p| p.as_str()) != Some("no double") {
                action += 1;
            }
            let Ok(d) = serde_json::from_value::<Decision>(row.data) else {
                continue;
            };
            if (!context.cube_enabled && d.kind == "cube")
                || d.decision_no != row.decision_no
                || d.player != row.player
                || d.kind != row.kind
                || !row.equity_loss.is_finite()
                || (d.equity_loss - row.equity_loss).abs() > 0.000000001
                || !evaluated(&d)
            {
                continue;
            }
            if ids::on_roll(match_state_id) != Some(d.player) {
                valid = false;
                break;
            }
            let Ok(board) = ids::decode_board(position_id, match_state_id) else {
                continue;
            };
            let Some(plan) = game_plan::classify_for_player(&board, d.player) else {
                continue;
            };
            let question_kind = crate::cube_context::decision_question_kind(&d.kind, &d.played);
            let dice = if d.kind == "checker" {
                let Some(dice) = d
                    .dice
                    .filter(|dice| dice.iter().all(|n| (1..=6).contains(n)))
                else {
                    continue;
                };
                dice.to_vec()
            } else {
                vec![0, 0]
            };
            let question_match_id = if d.kind == "cube" {
                ids::hide_dice(match_state_id)
            } else {
                Some(match_state_id.clone())
            }
            .and_then(|id| {
                if question_kind == "cube_response" {
                    ids::with_offer_marker(&id)
                } else {
                    Some(id)
                }
            });
            let Some(question_match_id) = question_match_id else {
                valid = false;
                break;
            };
            game_output.push(SourceDecision {
                plan,
                original_match_state: Some(match_state_id.clone()),
                question: MistakePracticeQuestion {
                    reference: MistakeReference {
                        job_id: Some(game.job_id),
                        imported_analysis_id: None,
                        game_no: game.game_no,
                        decision_no: d.decision_no,
                    },
                    kind: question_kind.into(),
                    position: Position {
                        cube_enabled: Some(context.cube_enabled),
                        id: row.position_uuid.unwrap_or(Uuid::nil()),
                        match_uuid: game.match_id,
                        ordinal: d.checker_no.unwrap_or(d.decision_no),
                        game_no: game.game_no,
                        ply: d.checker_no.unwrap_or(0),
                        player: d.player,
                        dice,
                        board,
                        position_id: position_id.clone(),
                        gnubg_match_id: question_match_id,
                        notation: String::new(),
                    },
                    players: [game.white.clone(), game.black.clone()],
                    engine: game.engine.clone(),
                    plies: Some(game.plies),
                    depth: Some(format!("{}-ply", game.plies)),
                    method: None,
                    source: Some(MistakeSource::Native),
                },
                decision: d,
            });
        }
        if valid {
            output.extend(game_output);
        }
    }
    Ok(output)
}
