//! XG-style PR for complete local analyses. The engine's original rating
//! remains authoritative for classic mode and for coverage checks.
use super::{CubeEquityUnit, Decision, evaluated_equities, performance_rating_value};
use crate::model::{MatchAnalysisSummary, PerformanceRatingSummary};
use serde::{Deserialize, Serialize};

pub(crate) mod sqlite;
#[cfg(test)]
mod tests;

pub(super) const METHOD: &str = "neondojo_xg_v1";
pub(crate) const PROFILE_PREFIX: &str = "XG-style PR v1 · ";

/// All observed rows as well as counted decisions. This keeps incomplete
/// legacy data distinguishable from a game with no relevant decisions.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Counts {
    checker: [i32; 2],
    cube: [i32; 2],
    unforced: [i32; 2],
    close: [i32; 2],
}

impl Counts {
    pub(crate) fn from_decisions(decisions: &[Decision]) -> Option<Self> {
        let mut counts = Self::default();
        for decision in decisions {
            counts.record(decision)?;
        }
        Some(counts)
    }

    pub(crate) fn merge(mut self, other: Self) -> Option<Self> {
        for side in 0..2 {
            self.checker[side] = self.checker[side].checked_add(other.checker[side])?;
            self.cube[side] = self.cube[side].checked_add(other.cube[side])?;
            self.unforced[side] = self.unforced[side].checked_add(other.unforced[side])?;
            self.close[side] = self.close[side].checked_add(other.close[side])?;
        }
        Some(self)
    }

    fn record(&mut self, d: &Decision) -> Option<()> {
        let side = usize::try_from(d.player).ok().filter(|&s| s < 2)?;
        let (action, counted) = classify(d)?;
        if action == Action::Checker {
            self.checker[side] += 1;
            self.unforced[side] += i32::from(counted);
        } else {
            self.cube[side] += 1;
            self.close[side] += i32::from(counted);
        }
        Some(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Checker,
    NoDouble,
    Double,
    Take,
    Drop,
}

/// Keep excluded actions in the sequence so an omitted offer cannot shift
/// subsequent decisions onto a different occurrence of the same position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RatedDecision {
    pub game: i32,
    pub number: i32,
    pub action: Action,
    pub loss: Option<f64>,
}

pub(crate) fn classify(d: &Decision) -> Option<(Action, bool)> {
    match d.kind.as_str() {
        "checker" => {
            if d.evaluation_status == "forced" && d.equity_loss == 0. {
                return Some((Action::Checker, false));
            }
            let (played, best) = evaluated_equities(d)?;
            // XG has its own search-time forced flag. Local engines
            // expose the evaluated alternatives, sometimes at mixed
            // depths. A missing candidate list cannot establish a tie.
            if d.checker_candidates.is_empty() {
                return None;
            }
            let (mut low, mut high) = (played, best);
            for c in &d.checker_candidates {
                if !c.equity.is_finite() {
                    return None;
                }
                low = low.min(c.equity);
                high = high.max(c.equity);
            }
            Some((Action::Checker, high - low >= 0.001 - 1e-12))
        }
        "cube" => {
            evaluated_equities(d)?;
            match d.played.as_str() {
                "take" => Some((Action::Take, true)),
                "drop" => Some((Action::Drop, true)),
                "double" | "no double" => {
                    let c = d.cube_evaluation.as_ref()?;
                    if !matches!(c.unit, CubeEquityUnit::Cubeful)
                        || ![c.no_double, c.double_take, c.double_pass]
                            .iter()
                            .all(|v| v.is_finite())
                    {
                        return None;
                    }
                    let doubled = d.played == "double";
                    Some((
                        if doubled {
                            Action::Double
                        } else {
                            Action::NoDouble
                        },
                        counts_offer(c.no_double, c.double_take, c.double_pass, doubled),
                    ))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// XG's published obvious-decision rules, with optional cashes as observed
/// in XG 2.10. A take or drop is a separate decision for the responder.
pub(crate) fn counts_offer(wait: f64, take: f64, pass: f64, doubled: bool) -> bool {
    if take >= pass && (wait - pass).abs() < 0.001 {
        return false;
    }
    doubled || (wait - take.min(pass) < 0.200 - 1e-12 && wait.max(take) >= -0.900)
}

pub(crate) fn multiplier(length: i32) -> f64 {
    if length == 1 { 1.5 } else { 1.0 }
}

pub(crate) fn project(
    summary: &MatchAnalysisSummary,
    length: i32,
    counts: Option<Counts>,
) -> Option<PerformanceRatingSummary> {
    let mut rating = super::validated_rating(summary)?.clone();
    if rating.method == METHOD || length < 0 {
        return None;
    }
    let counts = counts?;
    rating.method = METHOD.to_owned();
    rating.profile.insert_str(0, PROFILE_PREFIX);
    rating.multiplier = multiplier(length);
    for (i, p) in rating.players.iter_mut().enumerate() {
        let raw = &summary.players[i];
        if raw.player != i as i32
            || raw.checker_decisions != counts.checker[i]
            || raw.cube_decisions != counts.cube[i]
            || !(0..=counts.checker[i]).contains(&counts.unforced[i])
            || !(0..=counts.cube[i]).contains(&counts.close[i])
        {
            return None;
        }
        p.unforced_checker_moves = counts.unforced[i];
        p.close_cube_decisions = counts.close[i];
        p.normalized_equity_loss = raw.checker_equity_loss + raw.cube_equity_loss;
        if !p.normalized_equity_loss.is_finite() || p.normalized_equity_loss < 0.0 {
            return None;
        }
        p.value = performance_rating_value(
            p.normalized_equity_loss * rating.multiplier,
            i64::from(counts.unforced[i]) + i64::from(counts.close[i]),
        );
    }
    Some(rating)
}
