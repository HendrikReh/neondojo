pub mod catalog;
mod sqlite;
// Read-only statistics for exactly one native analysis job and its durable games.
use crate::domain_error::DomainResult;
use crate::{
    api::AppState,
    model::{Job, MatchAnalysisSummary},
};
use anyhow::Context;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize)]
pub struct JobAnalysisStatistics {
    pub job_id: Uuid,
    /// The authoritative persisted job summary, including partial progress; null before any summary exists.
    pub summary: Option<MatchAnalysisSummary>,
    /// Ordered source games in this job's scope. Coverage requires a committed game checkpoint.
    pub games: Vec<GameAnalysisStatistics>,
    /// Typed errors in checkpointed games; null when durable decision coverage cannot be verified.
    pub error_breakdown: Option<[PlayerErrorBreakdown; 2]>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GameAnalysisStatistics {
    /// Historical checkpoint evaluated before NoCube rules were recorded.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_cube_rule_reanalysis: bool,
    pub game_no: i32,
    pub white_score: i32,
    pub black_score: i32,
    pub crawford: bool,
    /// True only when this source game has a durable, complete checkpoint for this job.
    pub analyzed: bool,
    /// Null before checkpointing.
    pub summary: Option<MatchAnalysisSummary>,
    /// Typed errors for this complete checkpoint; null for missing or inconsistent durable coverage.
    pub error_breakdown: Option<[PlayerErrorBreakdown; 2]>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ErrorSeverityCounts {
    pub doubtful: i32,
    pub bad: i32,
    pub very_bad: i32,
    #[serde(default)]
    pub blunder: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlayerErrorBreakdown {
    pub player: i32,
    pub checker: ErrorSeverityCounts,
    pub cube: ErrorSeverityCounts,
}

struct GameRow {
    cube_enabled: Option<bool>,
    game_no: i32,
    white_score: i32,
    black_score: i32,
    crawford: bool,
    analyzed: bool,
    summary: Option<serde_json::Value>,
}

struct DecisionTotals {
    game_no: i32,
    player: i32,
    kind: String,
    decisions: i32,
    errors_doubtful: i32,
    errors_bad: i32,
    errors_very_bad: i32,
    errors_blunder: i32,
}

const NOT_MATCH_JOB: &str = "This job is not a match analysis";
const SOURCE_ADVANCED: &str =
    "The match advanced after this analysis; analyze the current match again";
const SOURCE_REMOVED: &str =
    "The source match was removed; retained decisions are position analysis only";

/// The game rows of a match without a game catalog, from its source `sgf`
/// and the job's `checkpoints`, in memory: reading statistics writes nothing.
async fn source_game_rows(
    sgf: String,
    checkpoints: Vec<(i32, serde_json::Value)>,
    game_no: Option<i32>,
) -> DomainResult<Vec<GameRow>> {
    let games =
        tokio::task::spawn_blocking(move || crate::import::parse_sgf(&sgf).map(|m| m.games))
            .await
            .map_err(anyhow::Error::from)??;
    Ok(games
        .into_iter()
        .filter(|g| game_no.is_none_or(|n| n == g.game_no))
        .map(|g| {
            let checkpoint = checkpoints.iter().find(|(n, _)| *n == g.game_no);
            GameRow {
                cube_enabled: g.cube_enabled,
                game_no: g.game_no,
                white_score: g.white_score,
                black_score: g.black_score,
                crawford: g.crawford,
                analyzed: checkpoint.is_some(),
                summary: checkpoint.map(|(_, s)| s.clone()),
            }
        })
        .collect())
}

/// A sum of saved losses at the six decimals they are saved with. A store
/// adds them in an order of its own, and PostgreSQL adds `float8` without
/// the compensation SQLite's `sum` applies, so the binary noise of the sum
/// differs between stores and between plans.
pub(crate) fn summed_loss(loss: f64) -> f64 {
    (loss * 1_000_000.0).round() / 1_000_000.0
}

fn build_game_statistics(
    row: GameRow,
    totals: &[DecisionTotals],
) -> anyhow::Result<GameAnalysisStatistics> {
    let needs_cube_rule_reanalysis = row.analyzed
        && row.cube_enabled == Some(false)
        && row
            .summary
            .as_ref()
            .and_then(|s| s["cube_enabled"].as_bool())
            != Some(false);
    let game_totals: Vec<_> = totals.iter().filter(|t| t.game_no == row.game_no).collect();
    let game_summary: Option<MatchAnalysisSummary> = if !row.analyzed {
        None
    } else {
        let saved = row
            .summary
            .context("Analyzed game checkpoint is missing summary")?;
        Some(serde_json::from_value(saved)?)
    };
    let error_breakdown = game_summary.as_ref().and_then(|summary| {
        let complete = summary.total_games == 1
            && summary.completed_games == 1
            && covers_summary(summary, &game_totals);
        complete.then(|| typed_errors(&game_totals))
    });
    Ok(GameAnalysisStatistics {
        needs_cube_rule_reanalysis,
        game_no: row.game_no,
        white_score: row.white_score,
        black_score: row.black_score,
        crawford: row.crawford,
        analyzed: row.analyzed,
        summary: game_summary,
        error_breakdown,
    })
}

pub(crate) async fn load_statistics(
    state: &AppState,
    id: Uuid,
) -> DomainResult<JobAnalysisStatistics> {
    sqlite::statistics(state, state.library(), id).await
}

/// The statistics of the match job `job` from its game rows and the totals
/// of its saved decisions.
fn assemble(
    id: Uuid,
    job: Job,
    rows: Vec<GameRow>,
    totals: Vec<DecisionTotals>,
) -> DomainResult<JobAnalysisStatistics> {
    let summary: Option<MatchAnalysisSummary> = job
        .result
        .map(serde_json::from_value)
        .transpose()
        .map_err(anyhow::Error::from)?;
    let all_totals: Vec<_> = totals.iter().collect();
    let games = rows
        .into_iter()
        .map(|row| build_game_statistics(row, &totals))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let checkpointed: Vec<_> = games.iter().filter(|game| game.analyzed).collect();
    let error_breakdown = summary.as_ref().and_then(|summary| {
        (summary.completed_games > 0
            && summary.completed_games as usize == checkpointed.len()
            && checkpointed
                .iter()
                .all(|game| game.error_breakdown.is_some())
            && covers_summary(summary, &all_totals))
        .then(|| typed_errors(&all_totals))
    });
    Ok(JobAnalysisStatistics {
        job_id: id,
        summary,
        games,
        error_breakdown,
    })
}

/// A saved summary is authoritative: incomplete decision storage must never
/// turn a missing typed count into an apparently valid zero.
fn covers_summary(summary: &MatchAnalysisSummary, totals: &[&DecisionTotals]) -> bool {
    if summary.players.iter().map(|p| p.player).collect::<Vec<_>>() != [0, 1] {
        return false;
    }
    let checker_count: i32 = totals
        .iter()
        .filter(|t| t.kind == "checker")
        .map(|t| t.decisions)
        .sum();
    summary.analyzed_moves == checker_count
        && summary.players.iter().all(|player| {
            [
                ("checker", player.checker_decisions),
                ("cube", player.cube_decisions),
            ]
            .into_iter()
            .all(|(kind, count)| {
                count >= 0
                    && totals
                        .iter()
                        .filter(|t| t.player == player.player && t.kind == kind)
                        .map(|t| t.decisions)
                        .sum::<i32>()
                        == count
            })
        })
}

fn typed_errors(totals: &[&DecisionTotals]) -> [PlayerErrorBreakdown; 2] {
    let mut players = [
        PlayerErrorBreakdown::default(),
        PlayerErrorBreakdown {
            player: 1,
            ..Default::default()
        },
    ];
    for total in totals {
        let player = &mut players[total.player as usize];
        let counts = if total.kind == "checker" {
            &mut player.checker
        } else {
            &mut player.cube
        };
        counts.doubtful += total.errors_doubtful;
        counts.bad += total.errors_bad;
        counts.very_bad += total.errors_very_bad;
        counts.blunder += total.errors_blunder;
    }
    players
}
