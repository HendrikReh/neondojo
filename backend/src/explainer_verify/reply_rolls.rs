//! Only flag explicit opponent roll counts contradicted by every applicable
//! move delta. Specific shots at one blot are not total hitting rolls.

use super::{CanonicalPositionFacts, FactViolation, normalize_move_text, split_clauses};
use crate::position_facts::MoveDeltaFacts;
use regex::Regex;
use std::collections::BTreeSet;
use std::sync::LazyLock;

static CLAIM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?x)\b(?:",
        r"(?<dance>tanzt|danc(?:es?|ing)|(?:cannot|can[’\x27]t|fails?\s+to)\s+(?:re-?)?enter|denies\s+entry|(?:blocked|stays?)\s+on\s+the\s+bar)|",
        r"(?<both>(?:re-?)?enters?\s+both(?:\s+checkers)?)|",
        r"(?<entry>(?:re-?)?enters?|(?:bar[-\s])?entry)|",
        r"(?<hit>trifft|schlägt|hits?|a\s+hit|hitting\s+rolls?)",
        r")\s+(?:(?:on|in|with|are|is|bei)\s+)?(?:(?:only|just)\s+)?",
        r"(?<count>\d{1,2})\s*(?:rolls?\s+)?(?:/|(?:out\s+)?of\s+|von\s+)36\b",
        r"|\b(?<shots>\d{1,2})\s+hitting\s+rolls?\s+(?:out\s+)?of\s+36\b",
        r"|\b(?<de_entry>\d{1,2})\s+von\s+36\s+würfen\s+einsetzen\b"
    ))
    .expect("valid opponent roll claim")
});

static SKIP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:wenn|nicht|etwa|du|if|would|could|might|not|never|before|about|cannot hit|fails? to hit|roughly|approximately|you can|you hit|you enter|you dance|your hitting|we)\b")
        .expect("valid roll qualifier")
});

// Entry is determined exclusively by the player's points 1..6. A later
// escape barrier can affect the next step without closing an entry point.
static FALSE_BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b(?:(?:[7-9]|1\d|2[0-4])(?:[- ]point|[-–](?:[7-9]|1\d|2[0-4]) prime)",
        r"|prime \((?:[7-9]|1\d|2[0-4])[-–](?:[7-9]|1\d|2[0-4])\))",
        r"(?:,? which| that)?(?: (?:traps|contains) [\w’' -]{1,60} and)? ",
        r"(?:blocks?|prevents?|hinders?) (?:the )?",
        r"(?:opponent['’]s )?(?:bar[- ]entry|re-?entry)\b"
    ))
    .expect("valid entry barrier claim")
});

type Count = fn(&MoveDeltaFacts) -> Option<i32>;

pub(super) fn check(
    facts: &CanonicalPositionFacts,
    text: &str,
    violations: &mut Vec<FactViolation>,
) {
    if facts.move_deltas.is_empty() {
        return;
    }
    for clause in split_clauses(text).flat_map(|clause| clause.split(':')) {
        let clause = normalize_move_text(clause).replace(['`', '_'], "");
        if SKIP.is_match(&clause) {
            continue;
        }
        if FALSE_BLOCK.is_match(&clause)
            && facts
                .move_deltas
                .iter()
                .any(|m| m.delta.opp_bar_entry_after.is_some())
        {
            violations.push(FactViolation {
                code: "BAR_ENTRY_OK",
                detail: "Only points 1–6 can block the opponent’s entry from the bar. Distinguish entering from moving on after entry.".into(),
            });
        }
        if !clause.contains("36")
            || !(super::OPP_SUBJECT_RE.is_match(&clause)
                || clause.contains("gegner")
                || clause.contains("facing "))
        {
            continue;
        }
        for cap in CLAIM.captures_iter(&clause) {
            let Some(number) = cap
                .name("count")
                .or_else(|| cap.name("shots"))
                .or_else(|| cap.name("de_entry"))
            else {
                continue;
            };
            let Ok(n) = number.as_str().parse::<i32>() else {
                continue;
            };
            let (code, event, count): (&str, &str, Count) = if cap.name("dance").is_some() {
                ("DANCE_ROLLS_OK", "no checker enters", |d| {
                    Some(d.opp_bar_entry_after.as_ref()?.dancing_rolls)
                })
            } else if cap.name("both").is_some() {
                ("BAR_ENTRY_OK", "two checkers enter", |d| {
                    d.opp_bar_entry_after.as_ref()?.double_entry_rolls
                })
            } else if cap.name("entry").is_some() || cap.name("de_entry").is_some() {
                ("BAR_ENTRY_OK", "at least one checker enters", |d| {
                    Some(d.opp_bar_entry_after.as_ref()?.entering_rolls)
                })
            } else {
                ("HIT_ROLLS_OK", "at least one blot is hit", |d| {
                    Some(d.hitting_rolls_faced_after)
                })
            };
            let expected: BTreeSet<i32> = facts
                .move_deltas
                .iter()
                .filter_map(|m| count(&m.delta))
                .collect();
            if !expected.is_empty() && !expected.contains(&n) {
                violations.push(FactViolation {
                    code,
                    detail: format!("The claim {n}/36 for '{event}' conflicts with the move deltas. Use the appropriate count out of 36 from {expected:?}."),
                });
            }
        }
    }
}
