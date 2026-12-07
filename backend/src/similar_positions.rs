//! Rank library checker positions by the number of checker-pips separating their boards.
#[cfg(test)]
use crate::store;
use crate::{
    api::{ApiError, ApiResult, AppState},
    model::Position,
    play::PlayStep,
    practice::evaluation::{PracticeAnswer, evaluate_now},
};
use serde::{Deserialize, Serialize};
use std::collections::BinaryHeap;
use uuid::Uuid;

mod history;
pub(crate) mod sqlite;
pub use history::{
    HistoryQuery, SaveSimilarPracticeSummary, SimilarPracticeHistory, SimilarPracticeSummary,
};
pub(crate) use history::{
    list_similar_practice_history_service, save_similar_practice_summary_service,
};

const RESULT_LIMIT: usize = 50;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimilarQuery {
    /// Include other occurrences from the source match and its copies. Defaults to false.
    #[serde(default)]
    pub include_current_match: bool,
    /// Require the same unordered dice pair as the target.
    #[serde(default)]
    pub same_dice: bool,
    /// Require the same match length, score from the mover's perspective, and Crawford state.
    /// For a money game target, require a money game.
    #[serde(default)]
    pub same_score: bool,
    /// Require the same cube value and ownership relative to the player on roll.
    #[serde(default)]
    pub same_cube: bool,
}

#[derive(Debug, Serialize)]
pub struct SimilarHit {
    pub position: Position,
    pub match_name: String,
    pub white: String,
    pub black: String,
    /// Minimum checker-pips needed to transform one arrangement into the other.
    pub distance: i32,
    /// Loss of the played move in the match's displayed native analysis;
    /// null without one.
    pub equity_loss: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct SimilarPositions {
    /// Up to 50 checker occurrences, nearest first.
    pub items: Vec<SimilarHit>,
}

#[derive(Debug, Serialize)]
pub struct CheckerPracticeAnswer {
    pub best: String,
    pub engine: String,
    pub depth: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckerPracticeMove {
    /// Complete ordered checker steps in board coordinates. An empty list is a forced pass.
    pub steps: Vec<PlayStep>,
}

/// A checker move graded like a Study answer: by the configured analysis
/// engine at no more than its practice depth. A forced pass is not evaluated
/// and has no engine, depth or equities.
#[derive(Debug, Serialize)]
pub struct CheckerPracticeScore {
    pub best: String,
    pub engine: Option<String>,
    pub depth: Option<String>,
    pub played: String,
    pub best_equity: Option<f64>,
    pub played_equity: Option<f64>,
    /// Best minus played normalized cubeful equity, from the mover's perspective.
    pub equity_loss: f64,
}



pub(crate) async fn find_similar(
    state: &AppState,
    id: Uuid,
    query: SimilarQuery,
) -> Result<SimilarPositions, crate::domain_error::DomainError> {
    sqlite::find_similar(state.library(), id, query).await
}


pub(crate) async fn reveal_practice_answer(
    state: &AppState,
    id: Uuid,
) -> Result<CheckerPracticeAnswer, crate::domain_error::DomainError> {
    let position = practice_position(state, id).await?;
    let answer = checker_answer(state, &position).await?;
    crate::play::require_review_available_in(state, position.match_uuid).await?;
    Ok(answer)
}


async fn practice_position(state: &AppState, id: Uuid) -> ApiResult<Position> {
    let position = crate::api::get_position_by_id(state, id).await?;
    if !matches!(position.dice.as_slice(), [1..=6, 1..=6]) {
        return Err(ApiError::invalid("Practice requires a checker roll"));
    }
    Ok(position)
}

pub(crate) async fn score_practice_move(
    state: &AppState,
    id: Uuid,
    input: CheckerPracticeMove,
) -> Result<CheckerPracticeScore, crate::domain_error::DomainError> {
    let position = practice_position(state, id).await?;
    let evaluation = evaluate_now(
        state,
        "checker",
        &position,
        &PracticeAnswer::Checker { steps: input.steps },
    )
    .await?;
    crate::play::require_review_available_in(state, position.match_uuid).await?;
    let (engine, plies) = evaluation.source();
    let (played_equity, best_equity) = evaluation.equities();
    Ok(CheckerPracticeScore {
        best: evaluation.best().to_owned(),
        engine: engine.map(str::to_owned),
        depth: plies.map(|plies| format!("{plies}-ply")),
        played: evaluation.chosen().to_owned(),
        best_equity,
        played_equity,
        equity_loss: evaluation.equity_loss(),
    })
}


async fn checker_answer(state: &AppState, position: &Position) -> ApiResult<CheckerPracticeAnswer> {
    let Some((best, engine, depth)) = crate::learning::saved_checker_move(state, position).await?
    else {
        return Err(ApiError::invalid(
            "The selected analysis has no supported checker answer for this position",
        ));
    };
    Ok(CheckerPracticeAnswer {
        best,
        engine,
        depth,
    })
}

/// First pip band searched around a target. A pass without 50 hits widens
/// it 4×; a full pass is repeated once at the distance of its 50th hit.
const INITIAL_PIP_BAND: i32 = 8;
/// Largest pip count of one side: 15 checkers on the bar.
const MAX_PIPS: i32 = 15 * 25;

struct Filter {
    target: Uuid,
    include_current_match: bool,
    source_match: Uuid,
    source_hash: Option<String>,
    same_dice: bool,
    same_score: bool,
    same_cube: bool,
}


/// The band of the next pass after a pass over `band` found `closest`, or
/// None when `closest` is final.
fn next_band(closest: &BinaryHeap<(i32, Uuid)>, band: i32) -> Option<i32> {
    match closest.peek() {
        // Every unread position is farther than `band`, so none beats the 50th.
        Some((worst, _)) if closest.len() == RESULT_LIMIT && *worst <= band => None,
        // One more pass reaching exactly the current 50th distance is
        // complete: that pass can only bring the 50th closer.
        Some((worst, _)) if closest.len() == RESULT_LIMIT => Some((*worst).min(MAX_PIPS)),
        _ => Some(band * 4),
    }
}

/// Keep `candidate` among the 50 nearest occurrences to `origin` in `closest`.
fn keep(
    closest: &mut BinaryHeap<(i32, Uuid)>,
    origin: &CheckerProfile,
    candidate: &CheckerProfile,
    id: Uuid,
) {
    let rank = (distance(origin, candidate), id);
    if closest.len() < RESULT_LIMIT {
        closest.push(rank);
    } else if closest.peek().is_some_and(|worst| rank < *worst) {
        *closest.peek_mut().expect("full heap") = rank;
    }
}


/// Own and opposing pip counts of the player on roll. A side's pip count is
/// the sum of its cumulative profile, and the distance adds both sides'
/// profile differences, so by the triangle inequality the sum of the own and
/// opposing pip differences of two positions never exceeds their distance.
/// These equal `public.checker_pips` (migration 0091) for every valid board.
fn pips(profile: &CheckerProfile) -> (i32, i32) {
    (profile[0].iter().sum(), profile[1].iter().sum())
}

type CheckerProfile = [[i32; 25]; 2];

fn profile(board: &[i32], player: i32) -> Option<CheckerProfile> {
    if !matches!(player, 0 | 1) {
        return None;
    }
    let board = crate::backgammon::board::validate_slice(board).ok()?;
    let mut profiles = [[0; 25]; 2];
    let mut remaining = [0; 2];
    // Each side's bar is point 25, and its borne-off checkers are at 0.
    // Count checkers across each boundary from 25 down to 1. Missing
    // checkers at point 0 are implicit, so bearoffs contribute correctly.
    for point in (1..=25).rev() {
        remaining[0] += board[point].max(0);
        remaining[1] += (-board[25 - point]).max(0);
        profiles[0][point - 1] = remaining[0];
        profiles[1][point - 1] = remaining[1];
    }
    if player == 1 {
        profiles.swap(0, 1);
    }
    Some(profiles)
}

fn distance(first: &CheckerProfile, second: &CheckerProfile) -> i32 {
    first
        .iter()
        .flatten()
        .zip(second.iter().flatten())
        .map(|(a, b)| (a - b).abs())
        .sum()
}


#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic boards with up to 15 checkers per side, some borne off,
    /// never mixing sides on a point.
    fn boards(count: usize) -> Vec<([i32; 26], i32)> {
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |limit: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % limit) as usize
        };
        (0..count)
            .map(|_| {
                let mut board = [0; 26];
                for side in 0..2 {
                    for _ in 0..(10 + next(6)) {
                        loop {
                            // Side 0 uses indices 1..=25, side 1 uses 0..=24.
                            let index = if side == 0 { 1 + next(25) } else { next(25) };
                            let sign = if side == 0 { 1 } else { -1 };
                            if board[index] * sign >= 0 {
                                board[index] += sign;
                                break;
                            }
                        }
                    }
                }
                (board, next(2) as i32)
            })
            .collect()
    }

    async fn insert_boards(pool: &sqlx::PgPool, boards: &[([i32; 26], i32)]) -> Vec<Uuid> {
        let sgf = "(;GM[6]FF[4]PW[Alice]PB[Bob]MI[length:7][game:0][ws:0][bs:0];W[31hefe])";
        let imported = store::import_match(
            pool,
            "similar.sgf",
            "sgf",
            sgf.as_bytes(),
            sgf,
            &crate::import::parse_sgf(sgf).unwrap(),
        )
        .await
        .unwrap();
        let rows: Vec<serde_json::Value> = boards
            .iter()
            .map(|(board, player)| serde_json::json!({"board": board, "player": player}))
            .collect();
        // One statement: the played-record trigger runs once.
        sqlx::query_scalar(
            "INSERT INTO positions(id,match_uuid,ordinal,game_no,ply,player,dice,board,position_id,gnubg_match_id,notation)
             SELECT gen_random_uuid(),$1,1000+t.ord::int,1,t.ord::int,(t.item->>'player')::int,ARRAY[3,1],
                    ARRAY(SELECT jsonb_array_elements_text(t.item->'board')::int),'synthetic','synthetic',''
             FROM jsonb_array_elements($2) WITH ORDINALITY AS t(item,ord)
             ORDER BY t.ord RETURNING id",
        )
        .bind(imported.r#match.id)
        .bind(serde_json::Value::Array(rows))
        .fetch_all(pool)
        .await
        .unwrap()
    }



    #[test]
    fn orientation_bar_and_bearoff_are_measured_in_checker_pips() {
        let mut board = [0; 26];
        board[25] = 1;
        board[1] = 1;
        board[17] = -2;
        let origin = profile(&board, 0).unwrap();
        let flipped: [i32; 26] = std::array::from_fn(|point| -board[25 - point]);
        assert_eq!(distance(&origin, &profile(&flipped, 1).unwrap()), 0);
        board[25] = 0;
        board[23] = 1;
        board[1] = 0;
        board[17] = -1;
        board[18] = -1;
        assert_eq!(distance(&origin, &profile(&board, 0).unwrap()), 4);
    }
}
