//! Single-position checkerplay AI explainer powered by the shared deterministic
//! [`crate::position_facts`] kernel and immutable [`crate::match_assessment::BASE_SYSTEM_PROMPT`].
//!
//! Used directly by the `neonjudge_eval` batch runner (and ready for future
//! single-position coaching in the NeonDojo desktop UI) so production prompts
//! and NeonJudge benchmark evaluations execute the exact same Rust code path.

use crate::{
    explainer_verify::{FactViolation, build_repair_user_prompt, verify_explanation_facts},
    match_assessment::{
        AssessmentProvider, BASE_SYSTEM_PROMPT_VERSION, GenerationTelemetry, TextCompletion,
        compose_system_prompt,
    },
    position_facts::{
        self, CanonicalPositionFacts, FACTS_SCHEMA_VERSION, GameContextFacts, MatchContextInput,
    },
};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// Default template identifier used for `prompt_label` tracking in NeonJudge.
pub const EXPLAINER_TEMPLATE_VERSION: &str = "neondojo-checker-explainer-v4";
/// Board representation identifier reported to NeonJudge analytics.
pub const DEFAULT_BOARD_REP: &str = "neondojo_facts_v1_2";
/// Default coaching instruction appended after the immutable `BASE_SYSTEM_PROMPT`.
pub const DEFAULT_EXPLAINER_PROMPT: &str = include_str!("position_explainer_prompt.txt");

const CHOOSE_MOVE_ADDENDUM: &str = "\
Blind move-selection task:
- You are NOT given engine evaluations or candidate moves.
- Choose the single best legal play for the roll.
- Your VERY FIRST line MUST be: `MOVE: <notation>` (e.g. `MOVE: 8/5* 7/5` or `MOVE: cannot move`).
- Follow with a concise explanation grounded strictly in `[CANONICAL_FACTS]`.";

/// Default `prompt_label` combining template version and deterministic facts schema version.
pub fn default_prompt_label() -> String {
    format!("{EXPLAINER_TEMPLATE_VERSION}+facts-v{FACTS_SCHEMA_VERSION}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExplainerPromptMode {
    EngineGrounded,
    PositionOnly,
}

impl ExplainerPromptMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::EngineGrounded => "engine_grounded",
            Self::PositionOnly => "position_only",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "engine_grounded" => Ok(Self::EngineGrounded),
            "position_only" => Ok(Self::PositionOnly),
            other => bail!(
                "unsupported prompt_mode {other:?} (expected engine_grounded or position_only)"
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExplainerFraming {
    SingleBest,
    Contrast,
    ChooseMove,
}

impl ExplainerFraming {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SingleBest => "single_best",
            Self::Contrast => "contrast",
            Self::ChooseMove => "choose_move",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "single_best" => Ok(Self::SingleBest),
            "contrast" => Ok(Self::Contrast),
            "choose_move" => Ok(Self::ChooseMove),
            other => bail!("unsupported framing_mode {other:?}"),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CandidateMoveInput {
    #[serde(rename = "move")]
    pub move_notation: String,
    #[serde(default)]
    pub equity: Option<f64>,
    #[serde(default)]
    pub diff: Option<f64>,
    #[serde(default)]
    pub win_pct: Option<f64>,
    #[serde(default)]
    pub gammon_pct: Option<f64>,
    #[serde(default)]
    pub bg_pct: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct PositionExplainRequest {
    /// Player-on-roll canonical 26-slot board (`points[0] <= 0` opponent bar,
    /// `points[1..=24]` positive = player moving `24 -> 1`, `points[25] >= 0` player bar).
    pub local_board: [i32; 26],
    pub dice: [i32; 2],
    pub match_context: MatchContextInput,
    pub game_context: Option<GameContextFacts>,
    pub prompt_mode: ExplainerPromptMode,
    pub framing: ExplainerFraming,
    pub target_move: Option<String>,
    pub contrast_move: Option<String>,
    pub candidates: Vec<CandidateMoveInput>,
    pub custom_coaching_prompt: Option<String>,
    pub language: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RenderedPositionPrompt {
    pub system_prompt: String,
    pub user_prompt: String,
    pub full_text: String,
    pub facts: CanonicalPositionFacts,
}

#[derive(Debug, Clone)]
pub struct PositionExplainOutput {
    pub rendered: RenderedPositionPrompt,
    pub response_text: String,
    pub telemetry: GenerationTelemetry,
    pub error_message: Option<String>,
    pub initial_violations: Vec<FactViolation>,
    /// Violations of `response_text`, the best draft.
    pub final_violations: Vec<FactViolation>,
    pub repair_attempts: usize,
    /// Why the last repair request failed. `response_text` is still a usable draft.
    pub repair_error: Option<String>,
}

/// Pure, deterministic prompt builder (Phases 2–4 of the NeonDojo prompt pipeline).
///
/// Guarantees:
/// 1. `system_prompt` always begins with immutable `BASE_SYSTEM_PROMPT` (KV-cache-stable).
/// 2. `user_prompt` always begins with non-removable `[CANONICAL_FACTS]` (never raw XGID).
/// 3. `PositionOnly` never leaks engine equities/diffs/win percentages.
/// 4. `ChooseMove` enforces `PositionOnly` and never leaks target, contrast, or candidates.
pub fn render_position_prompt(req: &PositionExplainRequest) -> Result<RenderedPositionPrompt> {
    if req.framing == ExplainerFraming::ChooseMove
        && req.prompt_mode != ExplainerPromptMode::PositionOnly
    {
        bail!("choose_move framing requires position_only prompt_mode");
    }

    let mut labeled_moves: Vec<(&str, &str)> = Vec::new();
    if req.framing != ExplainerFraming::ChooseMove {
        if let Some(target) = req
            .target_move
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            labeled_moves.push(("target_best", target));
        }
        if req.framing == ExplainerFraming::Contrast
            && let Some(contrast) = req
                .contrast_move
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            && req.target_move.as_deref().map(str::trim) != Some(contrast)
        {
            labeled_moves.push(("contrast_alternative", contrast));
        }
    }

    let facts = position_facts::build_from_local(
        &req.local_board,
        Some(req.dice),
        req.match_context,
        req.game_context.clone(),
        &labeled_moves,
    )?;

    let coaching = match (req.framing, req.custom_coaching_prompt.as_deref()) {
        (ExplainerFraming::ChooseMove, Some(custom)) if !custom.trim().is_empty() => {
            format!("{}\n\n{}", custom.trim(), CHOOSE_MOVE_ADDENDUM)
        }
        (ExplainerFraming::ChooseMove, _) => {
            format!(
                "{}\n\n{}",
                DEFAULT_EXPLAINER_PROMPT.trim(),
                CHOOSE_MOVE_ADDENDUM
            )
        }
        (_, Some(custom)) if !custom.trim().is_empty() => custom.trim().to_owned(),
        (_, _) => DEFAULT_EXPLAINER_PROMPT.trim().to_owned(),
    };
    let system_prompt = compose_system_prompt(&coaching);

    let mut user_prompt = facts.render_canonical_block();
    if let Some(lang) = req
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let _ = writeln!(user_prompt, "\nOutput language: {lang}");
    }

    if req.prompt_mode == ExplainerPromptMode::EngineGrounded && !req.candidates.is_empty() {
        let _ = writeln!(user_prompt, "\n[ENGINE_EVALUATION]");
        for (idx, cand) in req.candidates.iter().take(5).enumerate() {
            let eq = cand
                .equity
                .map_or_else(|| "n/a".into(), |v| format!("{v:+.3}"));
            let diff = cand
                .diff
                .map_or_else(String::new, |v| format!(" (diff {v:+.3})"));
            let probs = match (cand.win_pct, cand.gammon_pct, cand.bg_pct) {
                (Some(w), Some(g), Some(b)) => format!(" | W {w:.1}% / G {g:.1}% / BG {b:.1}%"),
                _ => String::new(),
            };
            let _ = writeln!(
                user_prompt,
                "  {}. `{}`: equity {}{}{}",
                idx + 1,
                cand.move_notation,
                eq,
                diff,
                probs
            );
        }
        let _ = writeln!(user_prompt, "[/ENGINE_EVALUATION]");
    }

    let _ = writeln!(user_prompt, "\n[TASK]");
    match req.framing {
        ExplainerFraming::ChooseMove => {
            let _ = writeln!(
                user_prompt,
                "Find the best legal checkerplay for roll {}-{}. Start your answer with `MOVE: <notation>`, then explain why it is best.",
                req.dice[0], req.dice[1]
            );
        }
        ExplainerFraming::Contrast => {
            let target = req.target_move.as_deref().unwrap_or("(best move)");
            if let Some(contrast) = req
                .contrast_move
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && contrast != target
            {
                let _ = writeln!(
                    user_prompt,
                    "Explain why `{target}` is superior to `{contrast}` for roll {}-{}.",
                    req.dice[0], req.dice[1]
                );
            } else {
                let _ = writeln!(
                    user_prompt,
                    "Explain why `{target}` is the best checkerplay for roll {}-{}.",
                    req.dice[0], req.dice[1]
                );
            }
        }
        ExplainerFraming::SingleBest => {
            let target = req.target_move.as_deref().unwrap_or("(best move)");
            let _ = writeln!(
                user_prompt,
                "Explain why `{target}` is the best checkerplay for roll {}-{}.",
                req.dice[0], req.dice[1]
            );
        }
    }

    let full_text = format!(
        "=== SYSTEM ({BASE_SYSTEM_PROMPT_VERSION}, facts v{FACTS_SCHEMA_VERSION}) ===\n{system_prompt}\n\n=== USER ===\n{user_prompt}"
    );
    Ok(RenderedPositionPrompt {
        system_prompt,
        user_prompt,
        full_text,
        facts,
    })
}

/// Render and execute a single-position checkerplay explanation via [`AssessmentProvider`].
pub async fn explain_position(
    provider: &AssessmentProvider,
    req: &PositionExplainRequest,
    max_tokens: Option<u32>,
) -> Result<PositionExplainOutput> {
    explain_position_with_repair(provider, req, max_tokens, 0).await
}

/// Render and execute a single-position checkerplay explanation with an optional
/// deterministic local verify -> self-repair loop (`max_repairs` bounded to 0..=2).
/// Returns the draft with the fewest violations.
pub async fn explain_position_with_repair(
    provider: &AssessmentProvider,
    req: &PositionExplainRequest,
    max_tokens: Option<u32>,
    max_repairs: usize,
) -> Result<PositionExplainOutput> {
    let rendered = render_position_prompt(req)?;
    let max_repairs = max_repairs.min(2);
    let first = match provider
        .generate_text(&rendered.system_prompt, &rendered.user_prompt, max_tokens)
        .await
    {
        Ok(d) => d,
        Err(err) => {
            return Ok(PositionExplainOutput {
                rendered,
                response_text: String::new(),
                telemetry: GenerationTelemetry::default(),
                error_message: Some(err),
                initial_violations: Vec::new(),
                final_violations: Vec::new(),
                repair_attempts: 0,
                repair_error: None,
            });
        }
    };

    let system_prompt = rendered.system_prompt.clone();
    Ok(
        repair_draft(rendered, req, first, max_repairs, async |user_prompt| {
            provider
                .generate_text(&system_prompt, &user_prompt, max_tokens)
                .await
        })
        .await,
    )
}

/// Asks `generate` to repair the best draft so far until it has no violations or
/// `max_repairs` is reached. A repair replaces the draft only when it has fewer
/// violations. The telemetry totals cover every reply, including rejected ones.
async fn repair_draft(
    rendered: RenderedPositionPrompt,
    req: &PositionExplainRequest,
    first: TextCompletion,
    max_repairs: usize,
    mut generate: impl AsyncFnMut(String) -> Result<TextCompletion, String>,
) -> PositionExplainOutput {
    let TextCompletion {
        mut text,
        mut telemetry,
    } = first;
    let initial_violations = verify_explanation_facts(&rendered.facts, req, &text);
    let mut violations = initial_violations.clone();
    let mut repair_attempts = 0usize;
    let mut repair_error = None;

    while !violations.is_empty() && repair_attempts < max_repairs {
        repair_attempts += 1;
        let repaired = match generate(build_repair_user_prompt(&rendered, &text, &violations)).await
        {
            Ok(repaired) => repaired,
            Err(err) => {
                repair_error = Some(err);
                break;
            }
        };
        telemetry.latency_ms += repaired.telemetry.latency_ms;
        telemetry.input_tokens += repaired.telemetry.input_tokens;
        telemetry.output_tokens += repaired.telemetry.output_tokens;
        telemetry.thinking_tokens += repaired.telemetry.thinking_tokens;

        let repaired_violations = verify_explanation_facts(&rendered.facts, req, &repaired.text);
        // An empty reply counts as a single violation but is worse than any text.
        if repaired.text.trim().is_empty() || repaired_violations.len() >= violations.len() {
            continue;
        }
        if repaired.telemetry.tokens_per_sec > 0.0 {
            telemetry.tokens_per_sec = repaired.telemetry.tokens_per_sec;
        }
        if repaired.telemetry.thinking_trace.is_some() {
            telemetry.thinking_trace = repaired.telemetry.thinking_trace;
        }
        text = repaired.text;
        violations = repaired_violations;
    }

    PositionExplainOutput {
        rendered,
        response_text: text,
        telemetry,
        error_message: None,
        initial_violations,
        final_violations: violations,
        repair_attempts,
        repair_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backgammon::initial_board;
    use crate::match_assessment::BASE_SYSTEM_PROMPT;

    fn sample_request(
        prompt_mode: ExplainerPromptMode,
        framing: ExplainerFraming,
    ) -> PositionExplainRequest {
        PositionExplainRequest {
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
            prompt_mode,
            framing,
            target_move: Some("8/5 6/5".into()),
            contrast_move: Some("13/10 24/23".into()),
            candidates: vec![
                CandidateMoveInput {
                    move_notation: "8/5 6/5".into(),
                    equity: Some(0.215),
                    diff: Some(0.0),
                    win_pct: Some(54.2),
                    gammon_pct: Some(15.1),
                    bg_pct: Some(0.6),
                },
                CandidateMoveInput {
                    move_notation: "13/10 24/23".into(),
                    equity: Some(0.042),
                    diff: Some(-0.173),
                    win_pct: Some(50.8),
                    gammon_pct: Some(13.0),
                    bg_pct: Some(0.5),
                },
            ],
            custom_coaching_prompt: None,
            language: None,
        }
    }

    #[test]
    fn system_prompt_always_starts_with_immutable_base_even_with_custom_prompt() {
        let mut req = sample_request(
            ExplainerPromptMode::EngineGrounded,
            ExplainerFraming::Contrast,
        );
        req.custom_coaching_prompt = Some("Write in two bullet points only.".into());
        let rendered = render_position_prompt(&req).unwrap();
        assert!(
            rendered
                .system_prompt
                .starts_with(BASE_SYSTEM_PROMPT.trim())
        );
        assert!(
            rendered
                .system_prompt
                .contains("Write in two bullet points only.")
        );
        assert!(rendered.user_prompt.starts_with("[CANONICAL_FACTS v1.2]"));
        assert!(rendered.user_prompt.contains("[ENGINE_EVALUATION]"));
        assert!(rendered.user_prompt.contains("`8/5 6/5`"));
        assert!(rendered.user_prompt.contains("`13/10 24/23`"));
        assert!(!rendered.full_text.contains("XGID="));
    }

    #[test]
    fn position_only_and_choose_move_preserve_strict_isolation() {
        let pos_only = render_position_prompt(&sample_request(
            ExplainerPromptMode::PositionOnly,
            ExplainerFraming::Contrast,
        ))
        .unwrap();
        assert!(!pos_only.user_prompt.contains("[ENGINE_EVALUATION]"));
        assert!(!pos_only.user_prompt.contains("0.215"));
        assert!(!pos_only.user_prompt.contains("54.2%"));

        // choose_move must reject engine_grounded
        assert!(
            render_position_prompt(&sample_request(
                ExplainerPromptMode::EngineGrounded,
                ExplainerFraming::ChooseMove,
            ))
            .is_err()
        );

        let blind = render_position_prompt(&sample_request(
            ExplainerPromptMode::PositionOnly,
            ExplainerFraming::ChooseMove,
        ))
        .unwrap();
        assert!(!blind.full_text.contains("8/5 6/5"));
        assert!(!blind.full_text.contains("13/10 24/23"));
        assert!(!blind.full_text.contains("[ENGINE_EVALUATION]"));
        assert!(blind.user_prompt.contains("MOVE: <notation>"));
        assert_eq!(
            default_prompt_label(),
            "neondojo-checker-explainer-v4+facts-v1.2"
        );
        assert!(DEFAULT_EXPLAINER_PROMPT.contains("Reserve `X/Y` slash notation strictly"));
    }
    const CLEAN: &str = "Play 8/5 6/5 to make your five point.";
    const ONE_VIOLATION: &str = "Make your five point.";
    const TWO_VIOLATIONS: &str = "Make your five point. Wait, actually that is it.";

    /// Runs the repair loop on scripted replies and returns the output and the repair prompts.
    async fn run_repairs(
        first: &str,
        replies: &[Result<&str, &str>],
    ) -> (PositionExplainOutput, Vec<String>) {
        let reply = |text: &str| TextCompletion {
            text: text.into(),
            telemetry: GenerationTelemetry {
                thinking_trace: Some(format!("thinking: {text}")),
                latency_ms: 10,
                output_tokens: 5,
                ..Default::default()
            },
        };
        let req = sample_request(
            ExplainerPromptMode::EngineGrounded,
            ExplainerFraming::SingleBest,
        );
        let rendered = render_position_prompt(&req).unwrap();
        let mut prompts = Vec::new();
        let mut replies = replies.iter();
        let out = repair_draft(rendered, &req, reply(first), 2, async |prompt| {
            prompts.push(prompt);
            match replies.next().expect("no further repair expected") {
                Ok(text) => Ok(reply(text)),
                Err(err) => Err((*err).to_owned()),
            }
        })
        .await;
        (out, prompts)
    }

    #[tokio::test]
    async fn a_worse_equal_or_empty_repair_does_not_replace_the_draft() {
        for replies in [
            [Ok(TWO_VIOLATIONS), Ok(TWO_VIOLATIONS)],
            [Ok("Take the five point."), Ok("")],
        ] {
            let (out, prompts) = run_repairs(ONE_VIOLATION, &replies).await;
            assert_eq!(out.response_text, ONE_VIOLATION);
            assert_eq!(out.final_violations, out.initial_violations);
            assert_eq!(out.final_violations.len(), 1);
            assert_eq!((out.repair_attempts, out.repair_error), (2, None));
            // The second request repairs the kept draft, not the rejected one.
            assert_eq!(prompts[0], prompts[1]);
            // Rejected replies still cost time and tokens.
            assert_eq!(
                (out.telemetry.latency_ms, out.telemetry.output_tokens),
                (30, 15)
            );
            assert_eq!(
                out.telemetry.thinking_trace,
                Some(format!("thinking: {ONE_VIOLATION}"))
            );
        }

        // One violation for an empty reply must not beat a draft with two.
        let (out, _) = run_repairs(TWO_VIOLATIONS, &[Ok(""), Ok("")]).await;
        assert_eq!(out.response_text, TWO_VIOLATIONS);
        assert_eq!(out.final_violations.len(), 2);
    }

    #[tokio::test]
    async fn better_repairs_replace_the_draft_until_it_is_clean() {
        let (out, prompts) = run_repairs(TWO_VIOLATIONS, &[Ok(ONE_VIOLATION), Ok(CLEAN)]).await;
        assert_eq!(out.response_text, CLEAN);
        assert_eq!(out.initial_violations.len(), 2);
        assert!(out.final_violations.is_empty());
        assert!(prompts[1].contains(ONE_VIOLATION));
        assert_eq!(
            out.telemetry.thinking_trace,
            Some(format!("thinking: {CLEAN}"))
        );

        let (out, prompts) = run_repairs(CLEAN, &[]).await;
        assert_eq!((out.repair_attempts, prompts.len()), (0, 0));
    }

    #[tokio::test]
    async fn a_failed_repair_keeps_the_draft_and_is_recorded() {
        let (out, prompts) =
            run_repairs(TWO_VIOLATIONS, &[Ok(ONE_VIOLATION), Err("timed out")]).await;
        assert_eq!(out.response_text, ONE_VIOLATION);
        assert_eq!(out.final_violations.len(), 1);
        assert_eq!((out.repair_attempts, prompts.len()), (2, 2));
        assert_eq!(out.repair_error.as_deref(), Some("timed out"));
        assert_eq!(out.error_message, None, "the draft itself is usable");
    }
}
