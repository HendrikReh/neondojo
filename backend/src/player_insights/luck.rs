//! Luck of the rolls of a match.
//!
//! A roll's luck is the equity the player on roll has after the best play of
//! the roll they got, minus the average of that equity over all 36 rolls they
//! could have got: the 21 distinct rolls, doubles weighted once and the
//! others twice. A blocked roll counts with the position left as it is. The
//! opening roll of a game is never a double, so its average runs over the 15
//! non-doubles. Equities are NeonGammon's 1-ply cubeful values in normalized
//! equity, the unit of equity losses; a game played without the cube uses
//! cubeless values.
//!
//! Rolls NeonGammon cannot evaluate, such as scores beyond 25-away, are left
//! out and counted. A match's luck is stored with the record revision it was
//! calculated from, so a changed match is calculated again.
use super::{PlayerStatsQuery, ROLLS, roll_index, sqlite};
use crate::{
    api::{ApiError, AppState},
    backgammon::initial_board,
    domain_error::DomainError,
    engines::context::Context,
    sqlite_store::{
        Priority,
        codec::{Board, Id, Json, Micros},
    },
};
use anyhow::{Context as _, Result};
use neongammon_engine::{CubeContext, Engine, MatchInfo};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The calculation stored with each result. Change it when the definition
/// or the engine's values change, so stored luck is calculated again.
pub const METHOD: &str = "neongammon_5.0.0_1ply_v1";
/// Matches one request calculates at most.
pub const MAX_BATCH: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LuckProgress {
    /// Matches calculated by this request.
    pub calculated: usize,
    /// Matches of the scope still to calculate.
    pub pending: usize,
}

/// Per-game roll luck summary for a single match.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameLuckSummary {
    pub game_no: i32,
    pub white_luck: f64,
    pub black_luck: f64,
}

/// Stored or freshly calculated roll luck summary for a single match.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchLuckSummary {
    pub match_id: Uuid,
    pub method: String,
    pub white_rolls: usize,
    pub black_rolls: usize,
    pub skipped_rolls: usize,
    pub white_luck: f64,
    pub black_luck: f64,
    pub games: Vec<GameLuckSummary>,
}

/// One recorded roll and where it was played.
#[derive(Debug, Clone)]
pub(crate) struct Roll {
    pub game_no: i32,
    pub player: i32,
    pub dice: [i32; 2],
    pub position_id: String,
    pub match_id: String,
    /// The first roll of a game from the starting position.
    pub opening: bool,
    pub cube_enabled: bool,
}

/// The luck of one match's rolls.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct MatchLuck {
    pub rolls: [usize; 2],
    pub skipped: usize,
    pub luck: [f64; 2],
    /// `[game_no, white luck, black luck]` in game order.
    pub games: Vec<(i32, f64, f64)>,
}

fn cube_context(context: &Context, cube_enabled: bool) -> Result<CubeContext> {
    Ok(CubeContext {
        cube_value: context.cube_value,
        owner: context.cube_owner,
        match_info: MatchInfo::new(context.away1, context.away2, context.is_crawford)?,
        jacoby: context.jacoby,
        beaver: false,
        // A dead cube makes NeonGammon use cubeless values.
        max_cube_value: if cube_enabled { 0 } else { context.cube_value },
    })
}

/// The best play's equity for each distinct roll; `None` for doubles at the
/// opening roll. `Ok(None)` when NeonGammon rejects the position's board,
/// cube or score.
fn roll_equities(
    engine: &Engine,
    board: &neongammon_engine::Board,
    cube: &CubeContext,
    opening: bool,
) -> Result<Option<[Option<f64>; 21]>> {
    use neongammon_engine::EngineError;
    let mut equities = [None; 21];
    for (index, [low, high]) in ROLLS.into_iter().enumerate() {
        if opening && low == high {
            continue;
        }
        let plays = match engine.checker_play_1ply(board, high, low, cube) {
            Ok(plays) => plays,
            Err(
                EngineError::InvalidBoard(_)
                | EngineError::InvalidCube(_)
                | EngineError::InvalidMatch(_),
            ) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let best = plays
            .first()
            .map(|play| play.cubeful_equity)
            .context("NeonGammon returned no play")?;
        anyhow::ensure!(best.is_finite(), "NeonGammon returned a non-finite equity");
        equities[index] = Some(best);
    }
    Ok(Some(equities))
}

/// The luck of the rolled dice against the weighted average of all rolls.
pub(crate) fn luck_of(equities: &[Option<f64>; 21], dice: [i32; 2]) -> Option<f64> {
    let (mut total, mut weight) = (0.0, 0.0);
    for (equity, [low, high]) in equities.iter().zip(ROLLS) {
        if let Some(equity) = equity {
            let w = if low == high { 1.0 } else { 2.0 };
            total += w * equity;
            weight += w;
        }
    }
    let rolled = equities[roll_index(dice[0], dice[1])?]?;
    (weight > 0.0).then(|| rolled - total / weight)
}

/// The luck of one roll; `None` when NeonGammon cannot evaluate its position.
fn roll_luck(engine: &Engine, roll: &Roll) -> Result<Option<f64>> {
    let Ok(context) = Context::decode(&roll.match_id) else {
        return Ok(None);
    };
    let Ok(board) = context.board(&roll.position_id, &roll.match_id) else {
        return Ok(None);
    };
    let Ok(cube) = cube_context(&context, roll.cube_enabled) else {
        return Ok(None);
    };
    let Some(equities) = roll_equities(engine, &board, &cube, roll.opening)? else {
        return Ok(None);
    };
    Ok(luck_of(&equities, roll.dice))
}

/// The luck of a match's rolls, in recorded order.
pub(crate) fn match_luck(engine: &Engine, rolls: &[Roll]) -> Result<MatchLuck> {
    let lucks = rolls
        .iter()
        .map(|roll| roll_luck(engine, roll))
        .collect::<Result<Vec<_>>>()?;
    let mut result = MatchLuck::default();
    for (roll, luck) in rolls.iter().zip(lucks) {
        let side = usize::from(roll.player == 1);
        let Some(luck) = luck else {
            result.skipped += 1;
            continue;
        };
        result.rolls[side] += 1;
        result.luck[side] += luck;
        if result.games.last().map(|game| game.0) != Some(roll.game_no) {
            result.games.push((roll.game_no, 0.0, 0.0));
        }
        if let Some(game) = result.games.last_mut() {
            if side == 0 {
                game.1 += luck;
            } else {
                game.2 += luck;
            }
        }
    }
    Ok(result)
}

/// The recorded rolls of a match and its record revision.
fn rolls(db: &Connection, match_id: Uuid) -> rusqlite::Result<Option<(i64, Vec<Roll>)>> {
    let Some(revision) = db
        .query_row(
            "SELECT source_revision FROM matches WHERE id = ?1",
            [Id(match_id)],
            |row| row.get::<_, i64>(0),
        )
        .map(Some)
        .or_else(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            error => Err(error),
        })?
    else {
        return Ok(None);
    };
    let start = initial_board();
    let rolls = db
        .prepare(
            "SELECT p.game_no, p.player, p.die1, p.die2, p.position_id, p.gnubg_match_id,
                 p.board, p.ordinal = (SELECT min(f.ordinal) FROM positions f
                     WHERE f.match_uuid = p.match_uuid AND f.game_no = p.game_no),
                 coalesce(g.cube_enabled, 1)
             FROM positions p
             LEFT JOIN match_games g ON g.match_uuid = p.match_uuid AND g.game_no = p.game_no
             WHERE p.match_uuid = ?1 ORDER BY p.ordinal",
        )?
        .query_map([Id(match_id)], |row| {
            let dice = [row.get(2)?, row.get(3)?];
            let board = row.get::<_, Board>(6)?.points();
            let first: bool = row.get(7)?;
            Ok(Roll {
                game_no: row.get(0)?,
                player: row.get(1)?,
                dice,
                position_id: row.get(4)?,
                match_id: row.get(5)?,
                opening: first && dice[0] != dice[1] && board.as_slice() == start.as_slice(),
                cube_enabled: row.get::<_, i64>(8)? != 0,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some((revision, rolls)))
}

fn store_match_luck(
    tx: &crate::sqlite_store::WriteTx<'_>,
    match_id: Uuid,
    revision: i64,
    luck: &MatchLuck,
) -> Result<bool, DomainError> {
    // Store only for the record the rolls were read from.
    let current: Option<i64> = tx
        .query_row(
            "SELECT source_revision FROM matches WHERE id = ?1",
            [Id(match_id)],
            |row| row.get(0),
        )
        .optional()?;
    if current != Some(revision) {
        return Ok(false);
    }
    tx.execute(
        "INSERT INTO match_luck (match_id, source_revision, method,
         engine_fingerprint, white_rolls, black_rolls, skipped_rolls,
         white_luck, black_luck, computed_at, games)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
     ON CONFLICT (match_id) DO UPDATE SET
         source_revision = excluded.source_revision, method = excluded.method,
         engine_fingerprint = excluded.engine_fingerprint,
         white_rolls = excluded.white_rolls, black_rolls = excluded.black_rolls,
         skipped_rolls = excluded.skipped_rolls,
         white_luck = excluded.white_luck, black_luck = excluded.black_luck,
         computed_at = excluded.computed_at, games = excluded.games",
        rusqlite::params![
            Id(match_id),
            revision,
            METHOD,
            crate::engines::neongammon_fingerprint(),
            luck.rolls[0] as i64,
            luck.rolls[1] as i64,
            luck.skipped as i64,
            luck.luck[0],
            luck.luck[1],
            Micros(tx.now()),
            Json(
                luck.games
                    .iter()
                    .map(|(game, white, black)| serde_json::json!([game, white, black]))
                    .collect::<Vec<_>>()
            ),
        ],
    )?;
    Ok(true)
}

/// Reads stored roll luck for a single match if up-to-date with the match's
/// current `source_revision` and calculation [`METHOD`].
pub(crate) async fn load_match_luck(
    state: &AppState,
    match_id: Uuid,
) -> Result<Option<MatchLuckSummary>, DomainError> {
    state
        .library()
        .read(move |db| -> Result<Option<MatchLuckSummary>, DomainError> {
            crate::play::require_review_available_sqlite(db, match_id)?;
            let exists: Option<i64> = db
                .query_row(
                    "SELECT source_revision FROM matches WHERE id = ?1",
                    [Id(match_id)],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(revision) = exists else {
                return Err(DomainError::missing());
            };
            let row = db
                .query_row(
                    "SELECT method, white_rolls, black_rolls, skipped_rolls,
                            white_luck, black_luck, games
                     FROM match_luck
                     WHERE match_id = ?1 AND source_revision = ?2 AND method = ?3",
                    rusqlite::params![Id(match_id), revision, METHOD],
                    |row| {
                        let method: String = row.get(0)?;
                        let white_rolls: i64 = row.get(1)?;
                        let black_rolls: i64 = row.get(2)?;
                        let skipped_rolls: i64 = row.get(3)?;
                        let white_luck: f64 = row.get(4)?;
                        let black_luck: f64 = row.get(5)?;
                        let games_json: Json<Vec<(i32, f64, f64)>> = row.get(6)?;
                        Ok(MatchLuckSummary {
                            match_id,
                            method,
                            white_rolls: usize::try_from(white_rolls.max(0)).unwrap_or(0),
                            black_rolls: usize::try_from(black_rolls.max(0)).unwrap_or(0),
                            skipped_rolls: usize::try_from(skipped_rolls.max(0)).unwrap_or(0),
                            white_luck,
                            black_luck,
                            games: games_json
                                .0
                                .into_iter()
                                .map(|(game_no, white_luck, black_luck)| GameLuckSummary {
                                    game_no,
                                    white_luck,
                                    black_luck,
                                })
                                .collect(),
                        })
                    },
                )
                .optional()?;
            Ok(row)
        })
        .await
}

fn commit_calculated_luck(
    tx: &crate::sqlite_store::WriteTx<'_>,
    match_id: Uuid,
    revision: i64,
    computed: MatchLuck,
) -> Result<MatchLuck, DomainError> {
    crate::play::require_review_available_sqlite(tx, match_id)?;
    if !store_match_luck(tx, match_id, revision, &computed)? {
        return Err(DomainError::conflict(
            "Match changed while calculating luck. Reload and retry.",
        ));
    }
    Ok(computed)
}

/// Calculates (and persists) roll luck for a single match using NeonGammon 1-ply.
pub(crate) async fn calculate_match_luck_service(
    state: &AppState,
    match_id: Uuid,
) -> Result<MatchLuckSummary, DomainError> {
    let library = state.library();
    let read = library
        .read(move |db| -> Result<_, DomainError> {
            crate::play::require_review_available_sqlite(db, match_id)?;
            Ok(rolls(db, match_id)?)
        })
        .await?;
    let Some((revision, match_rolls)) = read else {
        return Err(DomainError::missing());
    };
    let assets = crate::engines::neongammon_assets()
        .map_err(|error| DomainError::unavailable(format!("{error:#}")))?;
    let computed =
        tokio::task::spawn_blocking(move || match_luck(&assets.engine(true), &match_rolls))
            .await
            .map_err(anyhow::Error::from)??;
    let computed = library
        .write(move |tx| commit_calculated_luck(tx, match_id, revision, computed))
        .await?;
    Ok(MatchLuckSummary {
        match_id,
        method: METHOD.to_string(),
        white_rolls: computed.rolls[0],
        black_rolls: computed.rolls[1],
        skipped_rolls: computed.skipped,
        white_luck: computed.luck[0],
        black_luck: computed.luck[1],
        games: computed
            .games
            .into_iter()
            .map(|(game_no, white_luck, black_luck)| GameLuckSummary {
                game_no,
                white_luck,
                black_luck,
            })
            .collect(),
    })
}

/// Calculate the luck of up to `max_matches` matches of the scope still
/// without it, latest first, and report what is left. Each match is stored
/// on its own, so a cancelled request keeps the matches it finished.
pub(crate) async fn calculate_service(
    state: &AppState,
    query: PlayerStatsQuery,
    max_matches: usize,
) -> Result<LuckProgress, DomainError> {
    if !(1..=MAX_BATCH).contains(&max_matches) {
        return Err(
            ApiError::invalid(format!("max_matches must be between 1 and {MAX_BATCH}")).into(),
        );
    }
    let library = state.library();
    let pending = library
        .read(move |db| -> Result<Vec<Uuid>, DomainError> {
            sqlite::require(db, query.player)?;
            Ok(sqlite::pending_luck(db, &query, max_matches)?)
        })
        .await?;
    let assets = if pending.is_empty() {
        None
    } else {
        Some(
            crate::engines::neongammon_assets()
                .map_err(|error| DomainError::unavailable(format!("{error:#}")))?,
        )
    };
    let mut calculated = 0;
    for match_id in pending {
        let read = library
            .read(move |db| -> Result<_, DomainError> { Ok(rolls(db, match_id)?) })
            .await?;
        let Some((revision, rolls)) = read else {
            continue;
        };
        let Some(assets) = assets.clone() else {
            break;
        };
        let luck = tokio::task::spawn_blocking(move || match_luck(&assets.engine(true), &rolls))
            .await
            .map_err(anyhow::Error::from)??;
        let stored = library
            .write_with(Priority::Background, move |tx| {
                store_match_luck(tx, match_id, revision, &luck)
            })
            .await?;
        calculated += usize::from(stored);
    }
    let left = library
        .read(move |db| -> Result<usize, DomainError> {
            Ok(sqlite::pending_luck(db, &query, usize::MAX)?.len())
        })
        .await?;
    Ok(LuckProgress {
        calculated,
        pending: left,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn deleted_match_cannot_publish_calculated_luck() {
        use crate::library::test_support::{MISSING_GNUBG, OnLibrary};
        let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
        let error = library
            .store()
            .write(|tx| commit_calculated_luck(tx, Uuid::new_v4(), 1, MatchLuck::default()))
            .await
            .unwrap_err();
        assert_eq!(error.kind, crate::domain_error::ErrorKind::Conflict);
        library.close().await;
    }

    #[test]
    fn luck_is_the_rolled_equity_minus_the_weighted_average() {
        // Every roll worth 0 except 6-6 worth 0.36: the average is 0.01.
        let mut equities = [Some(0.0); 21];
        equities[20] = Some(0.36);
        assert!((luck_of(&equities, [6, 6]).unwrap() - 0.35).abs() < 1e-12);
        assert!((luck_of(&equities, [2, 1]).unwrap() + 0.01).abs() < 1e-12);
        // The 36 ordered rolls' luck sums to zero.
        let total: f64 = (1..=6)
            .flat_map(|a| (1..=6).map(move |b| [a, b]))
            .map(|dice| luck_of(&equities, dice).unwrap())
            .sum();
        assert!(total.abs() < 1e-12);
    }

    #[test]
    fn the_opening_average_runs_over_the_non_doubles() {
        let mut equities = [None; 21];
        for (index, [low, high]) in ROLLS.into_iter().enumerate() {
            if low != high {
                equities[index] = Some(if [low, high] == [1, 3] { 0.15 } else { 0.0 });
            }
        }
        // 3-1 against 14 other non-doubles worth 0: average 0.01.
        assert!((luck_of(&equities, [3, 1]).unwrap() - 0.14).abs() < 1e-12);
        assert_eq!(luck_of(&equities, [4, 4]), None);
    }

    #[test]
    fn opening_roll_luck_matches_the_known_ranking() {
        let Ok(assets) = crate::engines::neongammon_assets() else {
            eprintln!("NeonGammon assets not installed: opening luck check skipped");
            return;
        };
        let engine = assets.engine(true);
        let equities = roll_equities(
            &engine,
            &neongammon_engine::STARTING_BOARD,
            &CubeContext::default(),
            true,
        )
        .unwrap()
        .unwrap();
        let luck = |dice: [i32; 2]| luck_of(&equities, dice).unwrap();
        // 3-1 makes the five point: one of the best opening rolls. 5-4 is
        // among the weakest.
        assert!(luck([3, 1]) > 0.0, "3-1 luck {}", luck([3, 1]));
        assert!(luck([5, 4]) < 0.0, "5-4 luck {}", luck([5, 4]));
        assert!(luck([3, 1]) > luck([6, 5]));
        // The 30 ordered opening rolls' luck averages to zero.
        let total: f64 = ROLLS
            .into_iter()
            .filter(|[low, high]| low != high)
            .map(|dice| 2.0 * luck(dice))
            .sum();
        assert!(total.abs() < 1e-9, "sum {total}");
        assert!(equities[roll_index(2, 2).unwrap()].is_none());
    }
}
