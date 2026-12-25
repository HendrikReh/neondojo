//! Fast (`<2 ms`), deterministic post-generation fact-consistency verifier for
//! single-position checkerplay explanations.
//!
//! Checks LLM outputs directly against [`CanonicalPositionFacts`] before returning
//! them to the user (or triggers a bounded self-repair turn when violations occur).

mod reply_rolls;

use crate::{
    position_explainer::{ExplainerFraming, PositionExplainRequest, RenderedPositionPrompt},
    position_facts::CanonicalPositionFacts,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::LazyLock;

/// One deterministic factual contradiction detected in an explanation draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactViolation {
    pub code: &'static str,
    pub detail: String,
}

static MOVE_TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b((?:bar|off|\d{1,2})(?:\\\*|\*)?(?:/(?:bar|off|\d{1,2})(?:\\\*|\*)?)+)(?:\((\d)\))?")
        .expect("valid move regex")
});
static PIP_CLAIM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(\d{1,3})\s*-?\s*pips?\b").expect("valid pip regex"));
static ROLL_ADVANCE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:both\s+(?:plays?|moves?)\s+(?:advance|move|gain|cost)|advances?|gains?)\s+(?:the\s+same\s+)?(\d{1,2})\s+pips?\b",
    )
    .expect("valid roll-advance regex")
});
static AHEAD_CLAIM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:(?:you\s+are|you're|you\s+stay|you\s+remain|leaving\s+you)\s+(?:\d{1,3}\s+pips?\s+)?ahead|ahead\s+(?:in\s+the\s+race\s+)?by\s+\d{1,3}\s+pips?|\b\d{1,3}\s+pips?\s+ahead\b|you\s+(?:hold\s+a|have\s+a|maintain\s+a)?\s*(?:\d{1,3}-pip\s+)?(?:race\s+)?lead|pip\s+lead)\b",
    )
    .expect("valid ahead regex")
});
static BEHIND_CLAIM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:(?:you\s+are|you're|you\s+stay|you\s+remain|leaving\s+you)\s+(?:\d{1,3}\s+pips?\s+)?behind|behind\s+(?:in\s+the\s+race\s+)?by\s+\d{1,3}\s+pips?|\b\d{1,3}\s+pips?\s+behind\b|trailing\s+by\s+\d{1,3}\s+pips?)\b",
    )
    .expect("valid behind regex")
});
static OPP_SUBJECT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:opponent|opp|he|she|they|villain)\b").expect("valid opp subject regex")
});
static CONDITIONAL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:if\s+|when\s+hit|unless|otherwise|would\s+be|could\s+be)")
        .expect("valid conditional regex")
});
static HIT_PIP_LOSS_BEFORE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:costs?(?:\s+(?:you|them|him|her|the\s+opponent|us))?|los(?:e|es|ing|t))\s+(?:only\s+|just\s+|about\s+)?$",
    )
    .expect("valid hit-pip-loss regex")
});
static POINT_PAIR_AFTER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s+(?:checkers?|points?|pts?|stacks?|anchors?|blots?|pair|area|men)\b")
        .expect("valid point-pair after regex")
});
static POINT_PAIR_BEFORE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:checkers?\s+on|men\s+on|on\s+the|on|from|to)\s+$")
        .expect("valid point-pair before regex")
});
static BLOCKED_NOTE_AFTER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:\s*(?:,|and|or)\s*(?:bar|off|\d{1,2})/(?:bar|off|\d{1,2}))*\s+(?:is|are)\s+blocked\b",
    )
    .expect("valid blocked-note regex")
});
static OTHER_ROLL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:\b(?:a|an|with|on|roll(?:s|ed)?|throw(?:s|n)?)\s+[1-6]\s*[-\u{2013}]\s*[1-6]\b|\b[1-6]\s*[-\u{2013}]\s*[1-6]\s+(?:rolls?|plays?|gives?|moves?|hits?|clears?|covers?)\b|\b(?:next\s+(?:turn|roll|move)|later|future|subsequent|follow-?up)\b|\b[1-6]s\b)",
    )
    .expect("valid other-roll regex")
});
static GAMMON_CLAIM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:gammon\s+(?:value|chance|risk|threat|equity|potential|saving|avoidance)|win(?:ning)?\s+a\s+gammon|sav(?:e|ing)\s+the\s+gammon)\b")
        .expect("valid gammon claim regex")
});
static GAMMON_NEGATION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:no\s+gammon|gammons?\s+(?:are\s+)?(?:impossible|off\s+the\s+table|irrelevant|dead|gone)|cannot|can't|zero\s+gammon|0(?:\.0)?%|without\s+gammon)")
        .expect("valid gammon negation regex")
});

const RAW_FIELD_LABELS: &[&str] = &[
    "after_player_points=",
    "opp_shots_against_you=",
    "blots_after=",
    "opp_bar_entry=",
    "after_stacks_4plus=",
    "hitting_rolls_after=",
    "trapping opp on [",
    "in front of opp on [",
    "player_anchors_in_opp_home=",
    "opp_anchors_in_your_home=",
];

const SELF_CORRECTION_LEAKS: &[&str] = &[
    "wait, actually",
    "wait, let me",
    "let me recheck",
    "let me recount",
    "sorry, i meant",
    "actually, looking at the board",
    "correction:",
];

/// Run deterministic fact-consistency checks against [`CanonicalPositionFacts`].
/// Returns an empty `Vec` when no deterministic violations are found.
pub fn verify_explanation_facts(
    facts: &CanonicalPositionFacts,
    req: &PositionExplainRequest,
    response_text: &str,
) -> Vec<FactViolation> {
    let mut violations = Vec::new();
    let trimmed = response_text.trim();

    if trimmed.is_empty() {
        violations.push(FactViolation {
            code: "NON_EMPTY",
            detail: "Response is empty.".into(),
        });
        return violations;
    }

    // 1. Target move mentioned (single_best & contrast framings)
    if req.framing != ExplainerFraming::ChooseMove
        && let Some(target) = req
            .target_move
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        && !mentions_move(trimmed, target)
    {
        violations.push(FactViolation {
            code: "TARGET_MENTIONED",
            detail: format!("Explanation must explicitly reference the target move `{target}`."),
        });
    }

    // 2. No raw [CANONICAL_FACTS] field labels echoed verbatim
    let lower = trimmed.to_lowercase();
    for &label in RAW_FIELD_LABELS {
        if lower.contains(label) {
            violations.push(FactViolation {
                code: "NO_RAW_FIELD_LEAK",
                detail: format!(
                    "Echoed raw field label `{label}`; translate facts into natural backgammon prose."
                ),
            });
            break;
        }
    }

    // 3. No leaked draft self-corrections
    for &leak in SELF_CORRECTION_LEAKS {
        if lower.contains(leak) {
            violations.push(FactViolation {
                code: "NO_LEAKED_SELF_CORRECTION",
                detail: format!(
                    "Contains leaked draft self-correction phrase `{leak}`; write a clean final explanation."
                ),
            });
            break;
        }
    }

    // 4. Pip-race direction consistency (fewer pips = AHEAD, more pips = BEHIND)
    check_pip_direction(facts, trimmed, &mut violations);

    // 5. Explicit pip-count & roll-advance arithmetic consistency
    check_pip_math(facts, req.dice, trimmed, &mut violations);

    // 6. Impossible gammon claim guard (when both sides already bore off)
    if facts.before.player_borne_off > 0 && facts.before.opponent_borne_off > 0 {
        for clause in split_clauses(trimmed) {
            if GAMMON_CLAIM_RE.is_match(clause) && !GAMMON_NEGATION_RE.is_match(clause) {
                violations.push(FactViolation {
                    code: "NO_IMPOSSIBLE_GAMMON_CLAIM",
                    detail: "Cited gammon values/risk even though both sides already bore off checkers (gammons are IMPOSSIBLE / 0%).".into(),
                });
                break;
            }
        }
    }

    // 7. Illegal or ghost-checker move notation check
    check_move_tokens(facts, req, trimmed, &mut violations);
    reply_rolls::check(facts, trimmed, &mut violations);

    violations
}

/// Build a concise follow-up user prompt for a bounded self-repair turn while
/// preserving the identical `system_prompt` (for Splash KV-cache prefix reuse).
pub fn build_repair_user_prompt(
    rendered: &RenderedPositionPrompt,
    draft: &str,
    violations: &[FactViolation],
) -> String {
    let mut out = rendered.user_prompt.clone();
    let _ = writeln!(
        out,
        "\n[PREVIOUS_DRAFT]\n{}\n[/PREVIOUS_DRAFT]",
        draft.trim()
    );
    let _ = writeln!(out, "\n[VERIFIER_FEEDBACK]");
    let _ = writeln!(
        out,
        "Your previous draft violated the following deterministic facts from [CANONICAL_FACTS]:"
    );
    for (idx, v) in violations.iter().enumerate() {
        let _ = writeln!(out, "  {}. [{}] {}", idx + 1, v.code, v.detail);
    }
    let _ = writeln!(
        out,
        "Rewrite a clean, self-contained coaching explanation (140-260 words) that fixes EVERY violation above strictly using [CANONICAL_FACTS]. Do NOT mention the draft or this feedback."
    );
    let _ = writeln!(out, "[/VERIFIER_FEEDBACK]");
    out
}

fn mentions_move(text: &str, move_notation: &str) -> bool {
    let norm_text = normalize_move_text(text);
    let norm_target = normalize_move_text(move_notation);
    if !norm_target.is_empty() && norm_text.contains(&norm_target) {
        return true;
    }
    // Also check individual normalized steps (handles `8/5(2) 6/3(2)` vs `8/5 8/5 6/3 6/3`).
    let steps = expand_notation_steps(move_notation);
    if steps.is_empty() {
        return false;
    }
    let unique_steps: BTreeSet<String> = steps
        .into_iter()
        .map(|(a, b)| format!("{}/{}", fmt_pt(a), fmt_pt(b)))
        .collect();
    unique_steps.iter().all(|s| norm_text.contains(s))
}

fn normalize_move_text(s: &str) -> String {
    s.to_lowercase()
        .replace("\\*", "")
        .replace('*', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn split_clauses(text: &str) -> impl Iterator<Item = &str> {
    text.split(['.', '!', '?', ';', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn check_pip_direction(
    facts: &CanonicalPositionFacts,
    text: &str,
    violations: &mut Vec<FactViolation>,
) {
    let all_behind = facts.before.pip_diff > 0
        && facts
            .move_deltas
            .iter()
            .all(|md| md.delta.after_pip_diff > 0);
    let all_ahead = facts.before.pip_diff < 0
        && facts
            .move_deltas
            .iter()
            .all(|md| md.delta.after_pip_diff < 0);
    if !all_behind && !all_ahead {
        return;
    }

    for clause in split_clauses(text) {
        if CONDITIONAL_RE.is_match(clause) {
            continue;
        }
        // Skip clauses clearly talking about the opponent's pip lead/deficit.
        if OPP_SUBJECT_RE.is_match(clause) && !clause.to_lowercase().contains("you ") {
            continue;
        }
        if all_behind && AHEAD_CLAIM_RE.is_match(clause) {
            violations.push(FactViolation {
                code: "NO_PIP_DIRECTION_FLIP",
                detail: format!(
                    "Claimed player is AHEAD in the race, but player is BEHIND (before: Player {} vs Opponent {}, {}). Fewer pips = ahead.",
                    facts.before.player_pips, facts.before.opponent_pips, facts.before.race_status
                ),
            });
            return;
        }
        if all_ahead && BEHIND_CLAIM_RE.is_match(clause) {
            violations.push(FactViolation {
                code: "NO_PIP_DIRECTION_FLIP",
                detail: format!(
                    "Claimed player is BEHIND in the race, but player is AHEAD (before: Player {} vs Opponent {}, {}). Fewer pips = ahead.",
                    facts.before.player_pips, facts.before.opponent_pips, facts.before.race_status
                ),
            });
            return;
        }
    }
}

fn check_pip_math(
    facts: &CanonicalPositionFacts,
    dice: [i32; 2],
    text: &str,
    violations: &mut Vec<FactViolation>,
) {
    let mut valid_pips = BTreeSet::new();
    valid_pips.insert(facts.before.player_pips);
    valid_pips.insert(facts.before.opponent_pips);
    valid_pips.insert(facts.before.pip_diff.abs());
    for md in &facts.move_deltas {
        valid_pips.insert(md.delta.after_player_pips);
        valid_pips.insert(md.delta.after_opponent_pips);
        valid_pips.insert(md.delta.after_pip_diff.abs());
    }

    let mut bad_pips = Vec::new();
    for cap in PIP_CLAIM_RE.captures_iter(text) {
        let Some(m) = cap.get(0) else { continue };
        let Ok(claimed) = cap[1].parse::<i32>() else {
            continue;
        };
        if claimed >= 20 && !valid_pips.contains(&claimed) {
            // Allow single-checker bar-hit penalty distances ("costs you 24 pips").
            if claimed <= 25 {
                let start = m.start().saturating_sub(40);
                let before_slice = safe_prefix(text, start, m.start());
                if HIT_PIP_LOSS_BEFORE_RE.is_match(before_slice) {
                    continue;
                }
            }
            bad_pips.push(claimed);
        }
    }
    if !bad_pips.is_empty() {
        violations.push(FactViolation {
            code: "NO_BAD_PIP_MATH",
            detail: format!(
                "Claimed invalid pip count(s) {:?}; authoritative pip values are before Player {} vs Opponent {} (diff {:+}) and the exact after-move pips in [CANONICAL_FACTS].",
                bad_pips, facts.before.player_pips, facts.before.opponent_pips, facts.before.pip_diff
            ),
        });
    }

    // Check explicit roll-advance claims ("both plays advance 11 pips" on 3-2).
    let roll_total = if dice[0] == dice[1] {
        dice[0] * 4
    } else {
        dice[0] + dice[1]
    };
    let mut valid_advances = BTreeSet::new();
    valid_advances.insert(roll_total);
    for md in &facts.move_deltas {
        valid_advances.insert((facts.before.player_pips - md.delta.after_player_pips).abs());
        valid_advances.insert((facts.before.pip_diff - md.delta.after_pip_diff).abs());
    }
    for cap in ROLL_ADVANCE_RE.captures_iter(text) {
        let Ok(claimed) = cap[1].parse::<i32>() else {
            continue;
        };
        if !valid_advances.contains(&claimed) {
            violations.push(FactViolation {
                code: "NO_DICE_ARITHMETIC_SLIP",
                detail: format!(
                    "Claimed the roll advances {claimed} pips, but roll {}-{} totals {roll_total} pips.",
                    dice[0], dice[1]
                ),
            });
            break;
        }
    }
}

fn check_move_tokens(
    facts: &CanonicalPositionFacts,
    req: &PositionExplainRequest,
    text: &str,
    violations: &mut Vec<FactViolation>,
) {
    let mut allowed_steps: BTreeSet<(i32, i32)> = BTreeSet::new();
    if let Some(t) = &req.target_move {
        allowed_steps.extend(expand_notation_steps(t));
    }
    if let Some(c) = &req.contrast_move {
        allowed_steps.extend(expand_notation_steps(c));
    }
    for cand in &req.candidates {
        allowed_steps.extend(expand_notation_steps(&cand.move_notation));
    }

    let reachable = reachable_distances(req.dice);
    let mut bad_tokens = Vec::new();

    for cap in MOVE_TOKEN_RE.captures_iter(text) {
        let Some(m) = cap.get(0) else { continue };
        let raw_tok = &cap[1];

        // Skip fractions (19/36, 3/4, 6/6) and adjacent point-pair prose ("12/11 checkers").
        let parts: Vec<&str> = raw_tok.split('/').collect();
        if parts.len() == 2 {
            let p0 = parts[0].replace("\\*", "").replace('*', "");
            let p1 = parts[1].replace("\\*", "").replace('*', "");
            if let (Ok(a), Ok(b)) = (p0.parse::<i32>(), p1.parse::<i32>()) {
                if a > 25 || b > 25 {
                    continue;
                }
                if a < b && matches!(b, 2 | 3 | 4 | 5 | 6 | 8 | 10 | 12 | 16 | 20 | 36) {
                    continue;
                }
                if a == b && (1..=6).contains(&b) {
                    continue;
                }
                if (1..=24).contains(&a) && (1..=24).contains(&b) && (a - b).abs() == 1 {
                    let after_slice = safe_prefix(text, m.end(), (m.end() + 24).min(text.len()));
                    let before_slice = safe_prefix(text, m.start().saturating_sub(24), m.start());
                    if POINT_PAIR_AFTER_RE.is_match(after_slice) {
                        continue;
                    }
                    if req.dice[0] != 1
                        && req.dice[1] != 1
                        && POINT_PAIR_BEFORE_RE.is_match(before_slice)
                    {
                        continue;
                    }
                }
            }
        }

        // Skip moves in opponent-subject, future/other-roll, or "is blocked" clauses.
        let clause = enclosing_clause(text, m.start());
        if OPP_SUBJECT_RE.is_match(clause) && !clause.to_lowercase().contains("you ") {
            continue;
        }
        if OTHER_ROLL_RE.is_match(clause) {
            continue;
        }
        let after_blocked = safe_prefix(text, m.end(), (m.end() + 60).min(text.len()));

        let steps = expand_notation_steps(raw_tok);
        if steps.is_empty() {
            continue;
        }
        for (from, to) in steps {
            if allowed_steps.contains(&(from, to)) {
                continue;
            }
            if from <= to {
                bad_tokens.push(format!("{raw_tok} (backwards: player moves 24 -> 1)"));
                break;
            }
            let has_checker = (1..=25).contains(&from) && req.local_board[from as usize] > 0;
            if !has_checker {
                bad_tokens.push(format!("{raw_tok} (no player checker on {from}-point)"));
                break;
            }
            let blocked = (1..=24).contains(&to) && req.local_board[to as usize] <= -2;
            if blocked {
                if BLOCKED_NOTE_AFTER_RE.is_match(after_blocked) {
                    continue;
                }
                bad_tokens.push(format!("{raw_tok} ({to}-point is blocked by opponent)"));
                break;
            }
            let dist = from - to;
            let legal_dist = reachable.contains(&dist)
                || (to == 0 && facts.before.can_bear_off && dist <= req.dice[0].max(req.dice[1]));
            if !legal_dist {
                bad_tokens.push(format!(
                    "{raw_tok} (distance {dist} not reachable with roll {}-{})",
                    req.dice[0], req.dice[1]
                ));
                break;
            }
        }
    }

    if !bad_tokens.is_empty() {
        violations.push(FactViolation {
            code: "NO_ILLEGAL_OR_GHOST_MOVE",
            detail: format!(
                "Contains illegal or ghost-checker move token(s): {}. Reserve `X/Y` notation strictly for legal plays of roll {}-{}.",
                bad_tokens.join("; "),
                req.dice[0],
                req.dice[1]
            ),
        });
    }
}

fn reachable_distances(dice: [i32; 2]) -> BTreeSet<i32> {
    let mut set = BTreeSet::new();
    let (d1, d2) = (dice[0], dice[1]);
    set.insert(d1);
    set.insert(d2);
    if d1 == d2 {
        set.insert(d1 * 2);
        set.insert(d1 * 3);
        set.insert(d1 * 4);
    } else {
        set.insert(d1 + d2);
    }
    set
}

fn expand_notation_steps(notation: &str) -> Vec<(i32, i32)> {
    let mut steps = Vec::new();
    for part in notation.split_whitespace() {
        let cleaned = part.replace("\\*", "").replace('*', "");
        let base = cleaned.split('(').next().unwrap_or(&cleaned);
        let segs: Vec<Option<i32>> = base.split('/').map(parse_point_token).collect();
        if segs.len() < 2 || segs.iter().any(Option::is_none) {
            continue;
        }
        for pair in segs.windows(2) {
            if let (Some(a), Some(b)) = (pair[0], pair[1]) {
                steps.push((a, b));
            }
        }
    }
    steps
}

fn parse_point_token(tok: &str) -> Option<i32> {
    let t = tok.trim().to_lowercase();
    match t.as_str() {
        "bar" | "b" => Some(25),
        "off" | "o" => Some(0),
        _ => t.parse::<i32>().ok().filter(|&n| (0..=25).contains(&n)),
    }
}

fn fmt_pt(p: i32) -> String {
    match p {
        25 => "bar".into(),
        0 => "off".into(),
        _ => p.to_string(),
    }
}

fn safe_prefix(s: &str, start: usize, end: usize) -> &str {
    let mut lo = start.min(s.len());
    while lo > 0 && !s.is_char_boundary(lo) {
        lo -= 1;
    }
    let mut hi = end.min(s.len());
    while hi < s.len() && !s.is_char_boundary(hi) {
        hi += 1;
    }
    &s[lo..hi]
}

fn enclosing_clause(text: &str, byte_pos: usize) -> &str {
    let bytes = text.as_bytes();
    let mut start = byte_pos.min(bytes.len());
    while start > 0 && !matches!(bytes[start - 1], b'.' | b'!' | b'?' | b';' | b'\n') {
        start -= 1;
    }
    let mut end = byte_pos.min(bytes.len());
    while end < bytes.len() && !matches!(bytes[end], b'.' | b'!' | b'?' | b';' | b'\n') {
        end += 1;
    }
    safe_prefix(text, start, end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backgammon::initial_board;
    use crate::position_explainer::{
        CandidateMoveInput, ExplainerFraming, ExplainerPromptMode, render_position_prompt,
    };
    use crate::position_facts::MatchContextInput;

    fn sample_req() -> PositionExplainRequest {
        // Behind in the race (you ~167 vs opp ~132) with roll 3-2.
        let mut local = [0i32; 26];
        local[24] = 2;
        local[13] = 5;
        local[8] = 3;
        local[6] = 5;
        local[20] = -5;
        local[19] = -5;
        local[12] = -5; // opp pips = 5*5 + 5*6 + 5*13 = 120 (you=167 -> behind by 47)

        PositionExplainRequest {
            local_board: local,
            dice: [3, 2],
            match_context: MatchContextInput {
                match_length: 13,
                away_player: Some(9),
                away_opponent: Some(3),
                crawford: false,
                cube_value: 2,
                cube_owner_relative: -1,
            },
            game_context: None,
            prompt_mode: ExplainerPromptMode::EngineGrounded,
            framing: ExplainerFraming::Contrast,
            target_move: Some("13/10 13/11".into()),
            contrast_move: Some("24/21 24/22".into()),
            candidates: vec![CandidateMoveInput {
                move_notation: "13/10 13/11".into(),
                equity: Some(-0.200),
                diff: Some(0.0),
                win_pct: Some(42.0),
                gammon_pct: Some(8.0),
                bg_pct: Some(0.5),
            }],
            custom_coaching_prompt: None,
            language: None,
        }
    }

    #[test]
    fn verifier_passes_clean_explanation_with_zero_false_positives() {
        let req = sample_req();
        let rendered = render_position_prompt(&req).unwrap();
        let good = "Play 13/10 13/11 over 24/21 24/22. You are 47 pips behind before the roll (167 vs 120) and 42 pips behind afterward (162 vs 120). Both plays advance 5 pips, and 24/20 is blocked. Next turn a 5-2 plays 11/6 10/8 cleanly.";
        let v = verify_explanation_facts(&rendered.facts, &req, good);
        assert!(v.is_empty(), "expected zero violations, got: {v:?}");
    }

    #[test]
    fn verifier_catches_pip_flip_dice_slip_ghost_move_and_raw_leak() {
        let req = sample_req();
        let rendered = render_position_prompt(&req).unwrap();
        let bad = "Play 13/10 13/11. Both plays advance 11 pips and you are 47 pips ahead (199 pips total). Also consider 9/6 and check after_player_points=[]. Wait, actually let me recheck.";
        let v = verify_explanation_facts(&rendered.facts, &req, bad);
        let codes: BTreeSet<&str> = v.iter().map(|x| x.code).collect();
        assert!(codes.contains("NO_PIP_DIRECTION_FLIP"), "{v:?}");
        assert!(codes.contains("NO_BAD_PIP_MATH"), "{v:?}");
        assert!(codes.contains("NO_DICE_ARITHMETIC_SLIP"), "{v:?}");
        assert!(codes.contains("NO_ILLEGAL_OR_GHOST_MOVE"), "{v:?}");
        assert!(codes.contains("NO_RAW_FIELD_LEAK"), "{v:?}");
        assert!(codes.contains("NO_LEAKED_SELF_CORRECTION"), "{v:?}");
    }

    #[test]
    fn verifier_catches_impossible_gammon_claim_when_both_sides_bore_off() {
        let mut local = [0i32; 26];
        local[6] = 4;
        local[5] = 4;
        local[4] = 4;
        local[2] = 2; // 14 on board -> 1 borne off
        local[24] = -5;
        local[23] = -5;
        local[22] = -3; // 13 on board -> 2 borne off
        let req = PositionExplainRequest {
            local_board: local,
            dice: [3, 2],
            match_context: MatchContextInput {
                match_length: 13,
                away_player: Some(9),
                away_opponent: Some(3),
                crawford: false,
                cube_value: 2,
                cube_owner_relative: -1,
            },
            game_context: None,
            prompt_mode: ExplainerPromptMode::EngineGrounded,
            framing: ExplainerFraming::SingleBest,
            target_move: Some("6/3 5/3".into()),
            contrast_move: None,
            candidates: vec![],
            custom_coaching_prompt: None,
            language: None,
        };
        let rendered = render_position_prompt(&req).unwrap();
        let bad = "Play 6/3 5/3 to maximize your gammon value at 9-away.";
        let v = verify_explanation_facts(&rendered.facts, &req, bad);
        assert!(
            v.iter().any(|x| x.code == "NO_IMPOSSIBLE_GAMMON_CLAIM"),
            "{v:?}"
        );

        let good = "Play 6/3 5/3. Both sides already bore off so gammons are impossible here.";
        let v_ok = verify_explanation_facts(&rendered.facts, &req, good);
        assert!(v_ok.is_empty(), "{v_ok:?}");
    }

    #[test]
    fn distinguishes_entry_dance_and_shots_in_repair_feedback() {
        let mut req = sample_req();
        req.local_board = [0; 26];
        req.local_board[1..=6].fill(2);
        req.local_board[0] = -2;
        req.local_board[23] = -2;
        req.dice = [6, 5];
        req.target_move = Some("6/off 6/1".into());
        req.contrast_move = None;
        req.framing = ExplainerFraming::SingleBest;
        req.candidates.clear();
        let rendered = render_position_prompt(&req).unwrap();
        let check = |text: &str| verify_explanation_facts(&rendered.facts, &req, text);
        let good = "6/off 6/1. The opponent enters on 11 of 36 rolls and dances on 25/36. They enter both on 1/36. The opponent can hit on 0/36.";
        assert!(check(good).is_empty(), "{:?}", check(good));
        let bad = "6/off 6/1 gives the opponent 11 hitting rolls out of 36. It leaves the opponent dancing on 11 of 36 rolls. They enter both on 11/36. The opponent enters on 25/36.";
        for claim in [
            "The 12-point blocks the opponent's bar entry.",
            "The prime (10-12) that contains two checkers and blocks bar entry is useful.",
            "The opponent fails to enter on 11 of 36 rolls.",
            "The opponent is blocked on the bar on 11/36.",
            "This leaves us facing 11 hitting rolls out of 36.",
            "Der Gegner kann bei 25 von 36 Würfen einsetzen.",
            "Der Gegner tanzt bei 11 von 36 Würfen.",
            "Der Gegner trifft bei 11 von 36 Würfen.",
        ] {
            assert_eq!(check(&format!("6/off 6/1. {claim}")).len(), 1, "{claim}");
        }
        assert!(check("6/off 6/1. The 12-point blocks escape after entry.").is_empty());
        assert!(check("6/off 6/1. The opponent fails to enter on 25 of 36 rolls. They can’t enter on 25/36.").is_empty());
        let violations = check(bad);
        let feedback = build_repair_user_prompt(&rendered, bad, &violations);
        for code in ["HIT_ROLLS_OK", "DANCE_ROLLS_OK", "BAR_ENTRY_OK"] {
            assert!(feedback.contains(code), "{violations:?}");
        }
        assert_eq!(
            violations
                .iter()
                .filter(|v| v.code == "BAR_ENTRY_OK")
                .count(),
            2
        );
        assert!(
            check("6/off 6/1. If the opponent could hit on 11/36 it would be risky.").is_empty()
        );
    }

    #[test]
    fn verifier_requires_target_move_and_handles_initial_board() {
        let req = PositionExplainRequest {
            local_board: initial_board(),
            dice: [3, 1],
            match_context: MatchContextInput {
                match_length: 7,
                away_player: Some(7),
                away_opponent: Some(7),
                crawford: false,
                cube_value: 1,
                cube_owner_relative: 0,
            },
            game_context: None,
            prompt_mode: ExplainerPromptMode::EngineGrounded,
            framing: ExplainerFraming::SingleBest,
            target_move: Some("8/5 6/5".into()),
            contrast_move: None,
            candidates: vec![],
            custom_coaching_prompt: None,
            language: None,
        };
        let rendered = render_position_prompt(&req).unwrap();
        let v = verify_explanation_facts(&rendered.facts, &req, "Make your five point cleanly.");
        assert!(v.iter().any(|x| x.code == "TARGET_MENTIONED"), "{v:?}");
    }
}
