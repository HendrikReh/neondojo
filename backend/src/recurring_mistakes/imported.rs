//! Bounded foreign catalogs; native checkpoint ownership is decided before projection.
use super::{
    MistakePracticeQuestion, MistakeReference, MistakeSource, imported_projection,
    source::SourceDecision,
};
use crate::{game_plan, import::MatchFormat, imported_analysis::ImportedAnalysisData};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub(super) struct ImportedGame {
    pub(super) cube_enabled: Option<bool>,
    pub(super) match_id: Uuid,
    pub(super) game_no: i32,
    pub(super) format: MatchFormat,
    pub(super) white: String,
    pub(super) black: String,
}
pub(super) struct ImportedRow {
    pub(super) id: Uuid,
    pub(super) match_id: Uuid,
    pub(super) position_uuid: Option<Uuid>,
    pub(super) game_no: i32,
    pub(super) source_move_no: i32,
    pub(super) kind: String,
    pub(super) data: serde_json::Value,
}
pub(super) struct ImportedEvent {
    pub(super) event: crate::move_catalog::StoredMove,
    pub(super) checker_ply: Option<i32>,
}
pub(super) struct Imported {
    pub(super) games: Vec<ImportedGame>,
    pub(super) rows: Vec<ImportedRow>,
    pub(super) events: Vec<ImportedEvent>,
}
pub(super) fn reconstruct(imported: Imported) -> Vec<SourceDecision> {
    // match_moves is the immutable catalog produced by parse_sgf_source_moves.
    // Reuse it so analysis-bearing SGFs are not parsed or loaded on every request.
    let mut moves = HashMap::new();
    for ImportedEvent { event, checker_ply } in imported.events {
        if let Some(source) = imported_projection::source_move(&event, checker_ply) {
            moves.insert(
                (event.match_uuid, event.game_no, event.move_no),
                (event.position_uuid, source),
            );
        }
    }
    let mut by_game = HashMap::<_, Vec<_>>::new();
    for row in imported.rows {
        by_game
            .entry((row.match_id, row.game_no))
            .or_default()
            .push(row);
    }
    let mut output = vec![];
    for game in imported.games {
        let mut seen = HashSet::new();
        for row in by_game
            .remove(&(game.match_id, game.game_no))
            .unwrap_or_default()
        {
            let Ok(record) = serde_json::from_value::<ImportedAnalysisData>(row.data) else {
                continue;
            };
            if record.game_no != row.game_no
                || record.source_move_no != row.source_move_no
                || record.kind != row.kind
                || !seen.insert((row.source_move_no, row.kind.clone()))
            {
                continue;
            }
            let Some((position_uuid, source)) =
                moves.get(&(row.match_id, row.game_no, row.source_move_no))
            else {
                continue;
            };
            if row.position_uuid != *position_uuid {
                continue;
            }
            let Some(p) = imported_projection::project(
                &record,
                source,
                game.match_id,
                row.position_uuid,
                game.format,
                game.cube_enabled,
            ) else {
                continue;
            };
            let Some(plan) = game_plan::classify_for_player(&p.position.board, p.decision.player)
            else {
                continue;
            };
            let kind =
                crate::cube_context::decision_question_kind(&p.decision.kind, &p.decision.played);
            let method = if record.kind == "checker" {
                record
                    .candidates
                    .iter()
                    .find(|c| c.rank == 1)
                    .and_then(|c| c.method.as_deref())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(&record.method)
                    .to_owned()
            } else {
                record.method.clone()
            };
            let engine = match record
                .engine_version
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            {
                Some(version) => format!("{} {}", record.engine, version),
                None => record.engine,
            };
            output.push(SourceDecision {
                plan,
                original_match_state: None,
                decision: p.decision,
                question: MistakePracticeQuestion {
                    reference: MistakeReference {
                        job_id: None,
                        imported_analysis_id: Some(row.id),
                        game_no: row.game_no,
                        decision_no: row.source_move_no,
                    },
                    kind: kind.into(),
                    position: p.position,
                    players: [game.white.clone(), game.black.clone()],
                    engine,
                    plies: p.depth_plies,
                    depth: p.depth,
                    method: Some(method),
                    source: Some(match game.format {
                        MatchFormat::Xg => MistakeSource::Xg,
                        MatchFormat::Bgf => MistakeSource::Bgblitz,
                        MatchFormat::Sgf | MatchFormat::Mat | MatchFormat::Ogxm => {
                            MistakeSource::Sgf
                        }
                    }),
                },
            });
        }
    }
    output
}
