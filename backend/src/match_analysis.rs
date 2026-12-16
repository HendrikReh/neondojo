//! Native GNUbg game analysis, preserving the complete match context.
use crate::engine::{Candidate, Engine, parse_checker_candidates};
use crate::import::{
    ImportedMatch, ImportedPosition,
    sgf::{GameContext, Node, parse_importable_sgf_with_context, parse_trees, write_property},
};
use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use tokio::io::AsyncReadExt;

mod export_parse;
mod native;
pub mod xg;
use export_parse::*;
pub(crate) use native::retain_hint_paths;
use native::*;

pub const PERFORMANCE_RATING_METHOD: &str = "gnubg_emg_500_v1";
const NEONDOJO_RATING_METHOD: &str = "neondojo_emg_500_v1";
const CUBEFUL_RATING_PROFILE_SUFFIX: &str = "-ply cubeful deterministic";
const RULE_AWARE_RATING_PROFILE_SUFFIX: &str = "-ply source cube rules deterministic";

pub(crate) fn performance_rating_value(loss: f64, decisions: i64) -> Option<f64> {
    (decisions > 0).then(|| 500.0 * loss / decisions as f64)
}

pub(crate) fn performance_rating_profile(engine: &str, plies: i32) -> String {
    format!("{engine}; {plies}{CUBEFUL_RATING_PROFILE_SUFFIX}")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RatingMethod {
    Gnubg,
    NeonDojo,
}

impl RatingMethod {
    pub(crate) fn for_engine(engine: crate::engines::EngineId) -> Self {
        use crate::engines::EngineId;
        match engine {
            EngineId::Gnubg => Self::Gnubg,
            EngineId::NeonGammonNative
            | EngineId::TachiAi
            | EngineId::TachiAiEnhanced
            | EngineId::PureTd => Self::NeonDojo,
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Gnubg => PERFORMANCE_RATING_METHOD,
            Self::NeonDojo => NEONDOJO_RATING_METHOD,
        }
    }

    pub(crate) fn first_attempt_id(self) -> &'static str {
        match self {
            Self::Gnubg => "gnubg-original-choices-emg500-reached-positions-v1",
            Self::NeonDojo => "neondojo-original-choices-emg500-reached-positions-v1",
        }
    }

    /// Player history groups results by this label. Include the method and
    /// PureTD's split depths so different measurements cannot be pooled.
    pub(crate) fn profile(self, engine: &str, plies: i32, cubeful: bool) -> String {
        let mut label = if cubeful {
            performance_rating_profile(engine, plies)
        } else {
            format!("{engine}; {plies}{RULE_AWARE_RATING_PROFILE_SUFFIX}")
        };
        if self == Self::NeonDojo {
            if plies == 4 && engine.starts_with(crate::engines::EngineId::PureTd.product_name()) {
                label.push_str(" (3-ply checker)");
            }
            label.push_str(" · NeonDojo PR v1");
        }
        label
    }
}

/// Shared by the library browse query and player rating history.
pub(crate) fn valid_rating_profile(method: &str, profile: &str, engine: &str, plies: i32) -> bool {
    if method == xg::METHOD {
        return profile
            .strip_prefix(xg::PROFILE_PREFIX)
            .is_some_and(|classic| {
                [PERFORMANCE_RATING_METHOD, NEONDOJO_RATING_METHOD]
                    .into_iter()
                    .any(|base| valid_rating_profile(base, classic, engine, plies))
            });
    }
    let method = match method {
        PERFORMANCE_RATING_METHOD => RatingMethod::Gnubg,
        NEONDOJO_RATING_METHOD => RatingMethod::NeonDojo,
        _ => return false,
    };
    [true, false]
        .into_iter()
        .any(|cubeful| profile == method.profile(engine, plies, cubeful))
}

/// Return a whole-result rating only with complete native statistical coverage.
/// Callers selecting match overview values must also require a completed,
/// whole-match job (game_no IS NULL); a scoped game's result has the same format.
pub fn match_performance_rating(
    result: &serde_json::Value,
) -> Option<crate::model::PerformanceRatingSummary> {
    let summary: crate::model::MatchAnalysisSummary =
        serde_json::from_value(result.clone()).ok()?;
    validated_rating(&summary).cloned()
}

fn validated_rating(
    summary: &crate::model::MatchAnalysisSummary,
) -> Option<&crate::model::PerformanceRatingSummary> {
    let rating = summary.performance_rating.as_ref()?;
    if rating.multiplier != 1.0 && !(rating.method == xg::METHOD && rating.multiplier == 1.5) {
        return None;
    }
    if summary.total_games <= 0
        || summary.completed_games != summary.total_games
        || summary.analyzed_moves != summary.total_moves
        || summary.players.iter().any(|p| p.unavailable != 0)
        || rating.games != summary.total_games
        || !valid_rating_profile(
            &rating.method,
            &rating.profile,
            &summary.engine,
            summary.plies,
        )
    {
        return None;
    }
    for (index, player) in rating.players.iter().enumerate() {
        if player.player != index as i32
            || player.unforced_checker_moves < 0
            || player.close_cube_decisions < 0
            || !player.normalized_equity_loss.is_finite()
            || player.normalized_equity_loss < 0.0
        {
            return None;
        }
        let decisions = player
            .unforced_checker_moves
            .checked_add(player.close_cube_decisions)?;
        let expected = performance_rating_value(
            player.normalized_equity_loss * rating.multiplier,
            i64::from(decisions),
        );
        match (player.value, expected) {
            (Some(value), Some(expected))
                if value.is_finite() && (value - expected).abs() <= 1e-9 => {}
            (None, None) => {}
            _ => return None,
        }
    }
    Some(rating)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzedGame {
    #[serde(default = "crate::model::default_cube_enabled")]
    pub cube_enabled: bool,
    pub engine: String,
    pub game_no: i32,
    pub decisions: Vec<Decision>,
    /// Absent if the engine did not cover every rating decision in the game.
    #[serde(default)]
    pub statistics: Option<[NativePlayerStatistics; 2]>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NativePlayerStatistics {
    pub total_checker_moves: i32,
    pub total_cube_decisions: i32,
    pub unforced_checker_moves: i32,
    pub close_cube_decisions: i32,
    /// Combined normalized loss from the GNUbg export or NeonDojo's evaluated decisions.
    pub normalized_equity_loss: f64,
}

/// GNUbg's isCloseCubedecision uses single precision and a literal 1.0,
/// even in match play. Use the same rule for all engines before rounding.
pub(crate) fn close_cube(optimal: f64, take: f64) -> bool {
    (optimal as f32 - (take as f32).min(1.0)) < 0.16_f32
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CubeEquityUnit {
    Cubeful,
    Mwc,
}

/// Evidence for the one-ply Jacoby offer tie-break. Play feedback otherwise
/// retains only the minimum of the take/pass values, losing the predicted reply.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct JacobyCash {
    pub raw_no_double: f64,
    pub double_take: f64,
}

/// Recorded cube outcomes, from the player making the decision.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CubeEvaluation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jacoby_cash: Option<crate::match_analysis::JacobyCash>,
    pub unit: CubeEquityUnit,
    pub no_double: f64,
    pub double_take: f64,
    pub double_pass: f64,
    /// Cubeless win, gammon and backgammon chances followed by the three
    /// losing chances, for the same player. Absent in older checkpoints and
    /// for sources that do not record them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probabilities: Option<[f64; 6]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Decision {
    /// One-based sequence of all checker and cube decisions within this game.
    pub decision_no: i32,
    /// One-based imported checker position; also links its preceding no-double decision.
    /// Actual double/take/drop decisions have no checker number.
    pub checker_no: Option<i32>,
    /// Absolute color: 0 is White, 1 is Black.
    pub player: i32,
    /// Decision kind: "checker" or "cube".
    pub kind: String,
    /// Actual GNUbg checker notation, or "no double", "double", "take", "drop".
    pub played: String,
    /// Best checker notation or cube action under the native evaluation.
    pub best: String,
    /// Normalized cubeful equity of the actual decision, from this player's perspective.
    /// Cube equities use the cube value before an offer, including for its response.
    pub played_equity: Option<f64>,
    /// Best normalized cubeful equity from this player's perspective, in the same units.
    pub best_equity: Option<f64>,
    /// Nonnegative best-minus-played equity, rounded to GNUbg's six exported decimals.
    pub equity_loss: f64,
    /// Saved decision severity. Analysis views can reclassify the stored equity loss.
    pub severity: String,
    /// The original imported dice for checker decisions; absent for cube decisions.
    pub dice: Option<[i32; 2]>,
    /// "evaluated", "forced" or "unavailable". A forced dance has null equities
    /// and zero loss. "unavailable" has null equities, an empty best action and
    /// zero loss, and marks the analysis as partial, for example TachiAI's or
    /// PureTD's for a recorded double with a dead cube and its answer. Otherwise
    /// missing analysis for any evaluable decision fails the game analysis.
    pub evaluation_status: String,
    /// Ranked alternatives saved by local game and match analyses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checker_candidates: Vec<Candidate>,
    /// Saved outcomes. Older checkpoints may only contain played and best equity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cube_evaluation: Option<CubeEvaluation>,
}

pub fn game_count(sgf: &str) -> Result<i32> {
    tree_game_count(&crate::import::sgf::parse_trees(sgf)?)
}

fn tree_game_count(trees: &[Vec<Node>]) -> Result<i32> {
    for tree in trees {
        anyhow::ensure!(
            tree[0].get("GM").is_some_and(|v| v.as_slice() == ["6"]),
            "Only backgammon SGF is supported"
        );
    }
    Ok(i32::try_from(trees.len())?)
}

/// GNUbg exports six decimals. Use the same precision for classification and
/// filter boundaries instead of exposing binary subtraction noise.
pub(crate) fn rounded_equity_difference(played: f64, best: f64) -> f64 {
    ((best - played) * 1_000_000.0).round() / 1_000_000.0
}

pub(crate) fn normalized_loss(played: f64, best: f64) -> f64 {
    rounded_equity_difference(played, best).max(0.0)
}

/// Check that a saved native decision contains a consistent pair of equities.
pub(crate) fn evaluated_equities(d: &Decision) -> Option<(f64, f64)> {
    let (played, best) = d.played_equity.zip(d.best_equity)?;
    (d.evaluation_status == "evaluated"
        && (0..=1).contains(&d.player)
        && matches!(d.kind.as_str(), "checker" | "cube")
        && !d.best.trim().is_empty()
        && !d.played.trim().is_empty()
        && d.equity_loss.is_finite()
        && d.equity_loss >= 0.0
        && played.is_finite()
        && best.is_finite()
        && best >= played - 0.000001
        && (d.equity_loss - (best - played).max(0.0)).abs() <= 0.000001000001)
        .then_some((played, best))
}

pub(crate) fn decision(
    player: i32,
    kind: &str,
    played: &str,
    best: &str,
    equities: Option<(f64, f64)>,
) -> Decision {
    let loss = equities.map_or(0.0, |(played, best)| normalized_loss(played, best));
    Decision {
        decision_no: 0,
        checker_no: None,
        player,
        kind: kind.into(),
        played: played.into(),
        best: best.into(),
        played_equity: equities.map(|e| e.0),
        best_equity: equities.map(|e| e.1),
        equity_loss: loss,
        severity: crate::configuration::ErrorThresholds::default()
            .classify(loss)
            .as_str()
            .into(),
        dice: None,
        evaluation_status: if equities.is_some() {
            "evaluated"
        } else {
            "forced"
        }
        .into(),
        checker_candidates: vec![],
        cube_evaluation: None,
    }
}

/// A decision the engine has no evaluation for: no equities, no best action,
/// no loss. It keeps the analysis partial (see
/// [`PlayerAnalysisSummary::unavailable`](crate::model::PlayerAnalysisSummary)).
pub(crate) fn unavailable_decision(player: i32, kind: &str, played: &str) -> Decision {
    let mut result = decision(player, kind, played, "", None);
    result.evaluation_status = "unavailable".into();
    result
}

/// Only an explicitly corrected offer changes the usual preference at equality.
pub(crate) fn recommend_double(nd: f64, dt: f64, dp: f64, cash: Option<JacobyCash>) -> bool {
    dt.min(dp) > nd || (cash.is_some() && dt > dp && nd == dp)
}

/// The response values are already in the responder's perspective here.
pub(crate) fn cube_options(
    played: &str,
    nd: f64,
    dt: f64,
    dp: f64,
) -> Option<(&'static str, f64, f64)> {
    cube_options_with_cash(played, nd, dt, dp, None)
}

pub(crate) fn cube_options_with_cash(
    played: &str,
    nd: f64,
    dt: f64,
    dp: f64,
    cash: Option<JacobyCash>,
) -> Option<(&'static str, f64, f64)> {
    match played {
        "take" | "drop" => Some((
            if dt >= dp { "take" } else { "drop" },
            if played == "take" { dt } else { dp },
            dt.max(dp),
        )),
        "no double" | "double" => {
            let double = dt.min(dp);
            Some((
                if recommend_double(nd, dt, dp, cash) {
                    "double"
                } else {
                    "no double"
                },
                if played == "double" { double } else { nd },
                nd.max(double),
            ))
        }
        _ => None,
    }
}

pub(crate) fn evaluated_cube_decision(
    player: i32,
    played: &str,
    no_double: f64,
    double_take: f64,
    double_pass: f64,
) -> Result<Decision> {
    evaluated_cube_decision_with_cash(player, played, no_double, double_take, double_pass, None)
}

pub(crate) fn evaluated_cube_decision_with_cash(
    player: i32,
    played: &str,
    no_double: f64,
    double_take: f64,
    double_pass: f64,
    jacoby_cash: Option<JacobyCash>,
) -> Result<Decision> {
    let (best, actual, optimal) =
        cube_options_with_cash(played, no_double, double_take, double_pass, jacoby_cash)
            .context("Unsupported native cube decision")?;
    let mut result = decision(player, "cube", played, best, Some((actual, optimal)));
    result.cube_evaluation = Some(CubeEvaluation {
        jacoby_cash,
        unit: CubeEquityUnit::Cubeful,
        no_double,
        double_take,
        double_pass,
        probabilities: None,
    });
    Ok(result)
}

/// GNUbg skips the standard opening board. Custom positions can require cube
/// analysis even as the first recorded move. GetDPEq then checks score,
/// ownership and Crawford.
/// https://sources.debian.org/src/gnubg/1.05.002-2/analysis.c/
/// https://sources.debian.org/src/gnubg/1.05.002-2/eval.c/
pub(crate) fn requires_cube_analysis(position: &crate::import::ImportedPosition) -> Result<bool> {
    cube_analysis_available(
        &position.board,
        &position.match_id,
        position.player,
        position.cube_enabled,
    )
}

pub(crate) fn cube_analysis_available(
    board: &[i32],
    match_id: &str,
    player: i32,
    cube_enabled: bool,
) -> Result<bool> {
    if !cube_enabled || board == crate::backgammon::initial_board() {
        return Ok(false);
    }
    let id =
        crate::backgammon::ids::MatchId::decode(match_id).context("Invalid imported Match ID")?;
    Ok(id.can_double(player))
}

/// Aggregate one validated decision consistently for native and imported statistics.
pub(crate) fn accumulate_decision(
    players: &mut [crate::model::PlayerAnalysisSummary; 2],
    decision: &crate::match_analysis::Decision,
) -> Result<()> {
    let player = players
        .get_mut(decision.player as usize)
        .context("Invalid analysis player")?;
    match decision.kind.as_str() {
        "checker" => {
            player.checker_decisions += 1;
            player.checker_equity_loss += decision.equity_loss;
        }
        "cube" => {
            player.cube_decisions += 1;
            player.cube_equity_loss += decision.equity_loss;
        }
        _ => anyhow::bail!("Unknown analysis decision kind"),
    }
    if decision.evaluation_status == "forced" {
        player.forced_moves += 1;
    }
    if decision.evaluation_status == "unavailable" {
        player.unavailable += 1;
    }
    match decision.severity.as_str() {
        "doubtful" => player.doubtful += 1,
        "bad" => player.bad += 1,
        "blunder" => player.blunder += 1,
        "very_bad" => player.very_bad += 1,
        "none" => {}
        _ => anyhow::bail!("Unknown analysis error severity"),
    }
    Ok(())
}

#[cfg(test)]
mod tests;
