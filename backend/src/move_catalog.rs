//! Stable played-event identities, independent of engine analysis runs.
use crate::api::AppState;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub(crate) mod sqlite;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredMove {
    pub id: Uuid,
    pub match_uuid: Uuid,
    pub game_no: i32,
    /// One-based actual source event, including explicit cube actions.
    pub move_no: i32,
    pub kind: String,
    pub player: i32,
    pub notation: String,
    /// Checker notes use this canonical position occurrence; cube notes use id.
    pub position_uuid: Option<Uuid>,
    pub board: Vec<i32>,
    pub dice: Vec<i32>,
    pub position_id: String,
    pub gnubg_match_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GameDecisions {
    pub game_id: Uuid,
    pub game_no: i32,
    pub items: Vec<StoredMove>,
}

pub(crate) async fn load_game_decisions(
    state: &AppState,
    id: Uuid,
    game_no: i32,
) -> Result<GameDecisions, crate::domain_error::DomainError> {
    sqlite::game_decisions(state, id, game_no).await
}

pub(crate) async fn load_move(
    state: &AppState,
    id: Uuid,
) -> Result<StoredMove, crate::domain_error::DomainError> {
    sqlite::load_move(state, id).await
}

/// Optional compact-history indicators. Keyed by the exact occurrence.
#[derive(Clone, Copy, Default, Debug)]
pub struct HistoryMarks {
    pub note: bool,
    pub bookmark: bool,
    pub card: bool,
    pub rollout: bool,
}
