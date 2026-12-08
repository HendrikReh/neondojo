//! Grade a submitted answer against a saved decision or one fresh engine run.
use crate::{
    api::{ApiError, ApiResult, AppState},
    configuration::ErrorThresholds,
    engine::{Candidate, CubeEquities},
    engines::AnalysisEngine,
    imported_analysis::{ImportedAnalysisData, ImportedCandidate},
    match_analysis::{
        CubeEquityUnit, CubeEvaluation, Decision, cube_options, evaluated_equities, normalized_loss,
    },
    model::Position,
    move_assessments::after_play,
    play::PlayStep,
    practice::{self, CubeContext},
};
use anyhow::{Context, Result};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PracticeAnswer {
    Checker { steps: Vec<PlayStep> },
    CubeOffer { action: CubeOfferAction },
    CubeResponse { action: CubeResponseAction },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CubeOfferAction {
    NoDouble,
    Double,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CubeResponseAction {
    Take,
    Drop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PracticeVerdict {
    Best,
    Playable,
    Error,
    Forced,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PracticeProvenanceKind {
    Stored,
    Recomputed,
    Forced,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PracticeProvenance {
    pub kind: PracticeProvenanceKind,
    pub engine: Option<String>,
    pub plies: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PracticeEvaluation {
    pub verdict: PracticeVerdict,
    pub chosen: String,
    pub best: String,
    pub chosen_equity: Option<f64>,
    pub best_equity: Option<f64>,
    pub equity_loss: f64,
    pub provenance: PracticeProvenance,
    /// All cube outcomes behind a cube answer, from the answering player.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cube_evaluation: Option<CubeEvaluation>,
}

pub(crate) struct SavedEvaluation<'a> {
    pub(crate) engine: &'a str,
    pub(crate) plies: Option<i32>,
    pub(crate) decision: Option<&'a Decision>,
    pub(crate) candidates: &'a [Candidate],
    /// Imported checker projections may combine candidates of differing depths.
    pub(crate) native: bool,
}

impl PracticeProvenance {
    fn stored(solution: &SavedEvaluation<'_>) -> Option<Self> {
        (!solution.engine.trim().is_empty()).then(|| Self {
            kind: PracticeProvenanceKind::Stored,
            engine: Some(solution.engine.to_owned()),
            plies: solution.plies,
        })
    }

    fn recomputed(engine: String, plies: i32) -> Self {
        Self {
            kind: PracticeProvenanceKind::Recomputed,
            engine: Some(engine),
            plies: Some(plies),
        }
    }
}

fn proven_checker_depth(solution: &SavedEvaluation<'_>) -> Option<i32> {
    // GNUbg's move filter may finish candidates early and older cards omit
    // per-candidate depths; its 1-ply raw evaluation has no filter. NeonGammon
    // verifies each returned candidate depth.
    let plies = solution.plies?;
    if solution.native
        && (plies == 1
            || crate::engines::neongammon_version_has_cubeful_depth(solution.engine, plies))
    {
        Some(plies)
    } else {
        None
    }
}

pub(crate) const FORCED_PASS_ANSWER: &str = "Cannot move";

impl PracticeEvaluation {
    /// Verdict name and loss, for practice history.
    pub(crate) fn outcome(&self) -> (&'static str, f64) {
        let verdict = match self.verdict {
            PracticeVerdict::Best => "best",
            PracticeVerdict::Playable => "playable",
            PracticeVerdict::Error => "error",
            PracticeVerdict::Forced => "forced",
        };
        (verdict, self.equity_loss)
    }

    pub(crate) fn is_recomputed(&self) -> bool {
        matches!(self.provenance.kind, PracticeProvenanceKind::Recomputed)
    }

    pub(crate) fn chosen(&self) -> &str {
        &self.chosen
    }

    pub(crate) fn best(&self) -> &str {
        &self.best
    }

    /// Equities of the chosen and the best answer; missing for a forced pass.
    pub(crate) fn equities(&self) -> (Option<f64>, Option<f64>) {
        (self.chosen_equity, self.best_equity)
    }

    pub(crate) fn equity_loss(&self) -> f64 {
        self.equity_loss
    }

    /// Engine and depth that produced the grade; missing for a forced pass.
    pub(crate) fn source(&self) -> (Option<&str>, Option<i32>) {
        (self.provenance.engine.as_deref(), self.provenance.plies)
    }

    /// Grades a loss with the configured error threshold: no loss is best, a
    /// loss below the error threshold is playable, any larger loss an error.
    fn scored(
        chosen: &str,
        best: &str,
        chosen_equity: f64,
        best_equity: f64,
        provenance: PracticeProvenance,
        thresholds: ErrorThresholds,
    ) -> Option<Self> {
        if !chosen_equity.is_finite()
            || !best_equity.is_finite()
            || chosen_equity - best_equity > 0.0000005
        {
            return None;
        }
        let equity_loss = normalized_loss(chosen_equity, best_equity);
        if !equity_loss.is_finite() {
            return None;
        }
        let verdict = if equity_loss == 0.0 {
            PracticeVerdict::Best
        } else if equity_loss < thresholds.error {
            PracticeVerdict::Playable
        } else {
            PracticeVerdict::Error
        };
        Some(Self {
            verdict,
            chosen: chosen.into(),
            best: best.into(),
            chosen_equity: Some(chosen_equity),
            best_equity: Some(best_equity),
            equity_loss,
            provenance,
            cube_evaluation: None,
        })
    }

    fn forced_pass() -> Self {
        Self {
            verdict: PracticeVerdict::Forced,
            chosen: FORCED_PASS_ANSWER.into(),
            best: FORCED_PASS_ANSWER.into(),
            chosen_equity: None,
            best_equity: None,
            equity_loss: 0.0,
            provenance: PracticeProvenance {
                kind: PracticeProvenanceKind::Forced,
                engine: None,
                plies: None,
            },
            cube_evaluation: None,
        }
    }
}

#[derive(Clone, Copy)]
enum CubeAnswer {
    Offer(CubeOfferAction),
    Response(CubeResponseAction),
}

impl CubeAnswer {
    fn notation(self) -> &'static str {
        match self {
            Self::Offer(CubeOfferAction::NoDouble) => "no double",
            Self::Offer(CubeOfferAction::Double) => "double",
            Self::Response(CubeResponseAction::Take) => "take",
            Self::Response(CubeResponseAction::Drop) => "drop",
        }
    }

    fn allows(self, action: &str) -> bool {
        match self {
            Self::Offer(_) => matches!(action, "no double" | "double"),
            Self::Response(_) => matches!(action, "take" | "drop"),
        }
    }

    fn options(self, equities: CubeEquities) -> Option<(&'static str, f64, f64)> {
        let CubeEquities {
            no_double,
            take,
            pass,
            ..
        } = equities;
        match self {
            Self::Offer(_) => cube_options(self.notation(), no_double, take, pass),
            Self::Response(_) => {
                practice::cube_response_options(self.notation(), no_double, take, pass)
            }
        }
    }
}

enum CheckedAnswer {
    ForcedPass,
    Checker {
        board: [i32; 26],
    },
    Cube {
        context: CubeContext,
        answer: CubeAnswer,
    },
}

fn validate(kind: &str, position: &Position, answer: &PracticeAnswer) -> ApiResult<CheckedAnswer> {
    if let ("checker", PracticeAnswer::Checker { steps }) = (kind, answer) {
        practice::validate_checker_context(position)
            .map_err(|_| ApiError::invalid("This question has no valid checker context"))?;
        let board = practice::checker_turn(position, steps)
            .ok_or_else(|| ApiError::invalid("Play a complete legal checker move"))?;
        return Ok(if steps.is_empty() {
            CheckedAnswer::ForcedPass
        } else {
            CheckedAnswer::Checker { board }
        });
    }
    let answer = match (kind, answer) {
        ("cube_offer", PracticeAnswer::CubeOffer { action }) => CubeAnswer::Offer(*action),
        ("cube_response", PracticeAnswer::CubeResponse { action }) => CubeAnswer::Response(*action),
        _ => return Err(ApiError::invalid("Answer does not match the question type")),
    };
    let context = practice::cube_context(position, matches!(answer, CubeAnswer::Response(_)))
        .map_err(|_| ApiError::invalid("This question has no valid cube context"))?;
    Ok(CheckedAnswer::Cube { context, answer })
}

fn confirmed_decision<'a>(
    solution: &SavedEvaluation<'a>,
    position: &Position,
    kind: &str,
) -> Option<(&'a Decision, f64, f64)> {
    let decision = solution.decision?;
    if decision.kind != kind || decision.player != position.player {
        return None;
    }
    let (played, best) = evaluated_equities(decision)?;
    Some((decision, played, best))
}

fn stored_evaluation(
    position: &Position,
    solution: &SavedEvaluation<'_>,
    answer: &CheckedAnswer,
    thresholds: ErrorThresholds,
) -> Option<PracticeEvaluation> {
    let mut provenance = PracticeProvenance::stored(solution)?;
    match answer {
        CheckedAnswer::ForcedPass => None,
        CheckedAnswer::Checker { board } => {
            provenance.plies = proven_checker_depth(solution);
            if let Some((decision, played, best)) =
                confirmed_decision(solution, position, "checker")
            {
                let [a, b] = decision.dice?;
                if position.dice != [a, b] && position.dice != [b, a] {
                    return None;
                }
                let best_board = after_play(position, &decision.best)?;
                let played_board = after_play(position, &decision.played)?;
                let (notation, equity) = if board == &best_board {
                    (&decision.best, best)
                } else if board == &played_board && provenance.plies.is_some() {
                    (&decision.played, played)
                } else {
                    return None;
                };
                PracticeEvaluation::scored(
                    notation,
                    &decision.best,
                    equity,
                    best,
                    provenance,
                    thresholds,
                )
            } else {
                // Older position hints do not record per-candidate depths. Only
                // compare distinct candidates if the provider proves their depth.
                let mut first = solution.candidates.iter().filter(|entry| entry.rank == 1);
                let best = first.next()?;
                if first.next().is_some() {
                    return None;
                }
                let best_board = after_play(position, &best.notation)?;
                let chosen = if &best_board == board {
                    best
                } else {
                    provenance.plies?;
                    solution
                        .candidates
                        .iter()
                        .find(|c| after_play(position, &c.notation).as_ref() == Some(board))?
                };
                PracticeEvaluation::scored(
                    &chosen.notation,
                    &best.notation,
                    chosen.equity,
                    best.equity,
                    provenance,
                    thresholds,
                )
            }
        }
        CheckedAnswer::Cube { answer, .. } => {
            let (decision, played, best) = confirmed_decision(solution, position, "cube")?;
            if decision.dice.is_some()
                || !answer.allows(&decision.best)
                || !answer.allows(&decision.played)
            {
                return None;
            }
            let chosen = answer.notation();
            let equity = if chosen == decision.best {
                best
            } else if chosen == decision.played {
                played
            } else {
                return None;
            };
            let mut result = PracticeEvaluation::scored(
                chosen,
                &decision.best,
                equity,
                best,
                provenance,
                thresholds,
            )?;
            result.cube_evaluation = decision.cube_evaluation.clone();
            Some(result)
        }
    }
}

/// Grade from one verified XG record. An uncovered legal answer stays ungraded.
pub(crate) fn evaluate_xg_stored(
    kind: &str,
    position: &Position,
    saved: SavedEvaluation<'_>,
    record: &ImportedAnalysisData,
    answer: &PracticeAnswer,
    thresholds: ErrorThresholds,
) -> ApiResult<Option<PracticeEvaluation>> {
    let checked = validate(kind, position, answer)?;
    if matches!(checked, CheckedAnswer::ForcedPass) {
        return Ok(Some(PracticeEvaluation::forced_pass()));
    }
    if let Some(result) = stored_evaluation(position, &saved, &checked, thresholds) {
        return Ok(Some(result));
    }
    let CheckedAnswer::Checker { board } = checked else {
        return Ok(None);
    };
    Ok(comparable_xg_checker(
        position, &board, record, &saved, thresholds,
    ))
}

fn comparable_xg_checker(
    position: &Position,
    board: &[i32; 26],
    record: &ImportedAnalysisData,
    saved: &SavedEvaluation<'_>,
    thresholds: ErrorThresholds,
) -> Option<PracticeEvaluation> {
    fn equity(candidate: &ImportedCandidate) -> Option<f64> {
        candidate.equity.filter(|e| e.is_finite() && *e != -99.0)
    }
    let best = record.candidates.iter().find(|c| c.rank == 1)?;
    // XG can mix book, rollout and static evaluations in one candidate list.
    // Distinct checker plays need an explicitly matching evaluation level.
    if !matches!(best.method.as_deref(), Some("evaluation" | "xgroller"))
        || best.depth.as_deref().is_none_or(str::is_empty)
        || best.equity_kind != "cubeful"
    {
        return None;
    }
    let mut matching = record.candidates.iter().filter(|c| {
        c.rank > 0
            && c.method == best.method
            && c.depth == best.depth
            && c.depth_plies == best.depth_plies
            && c.equity_kind == best.equity_kind
            && after_play(position, &c.notation).as_ref() == Some(board)
    });
    let chosen = matching.next()?;
    let chosen_equity = equity(chosen)?;
    if matching.any(|c| equity(c).is_none_or(|e| (e - chosen_equity).abs() > 1e-7)) {
        return None;
    }
    PracticeEvaluation::scored(
        &chosen.notation,
        &best.notation,
        chosen_equity,
        equity(best)?,
        PracticeProvenance::stored(saved)?,
        thresholds,
    )
}

async fn fresh_checker(
    engine: AnalysisEngine,
    plies: i32,
    position: &Position,
    board: &[i32; 26],
    thresholds: ErrorThresholds,
) -> Result<PracticeEvaluation> {
    let (name, depth, chosen, best, chosen_eq, best_eq) = match engine {
        AnalysisEngine::Gnubg(engine) => {
            let analysis = engine
                .analyze_checker_choices(
                    &position.position_id,
                    &position.gnubg_match_id,
                    plies,
                    false,
                )
                .await?;
            let best = analysis
                .candidates
                .iter()
                .max_by(|a, b| {
                    a.equity
                        .total_cmp(&b.equity)
                        .then_with(|| b.rank.cmp(&a.rank))
                })
                .context("GNUbg omitted the best checker move")?;
            let chosen = analysis
                .candidates
                .iter()
                .find(|c| after_play(position, &c.notation).as_ref() == Some(board))
                .context("GNUbg omitted the submitted checker move")?;
            (
                analysis.engine,
                analysis.plies,
                chosen.notation.clone(),
                best.notation.clone(),
                chosen.equity,
                best.equity,
            )
        }
        AnalysisEngine::NeonGammon(engine) => {
            let candidates = engine
                .checker_boards(
                    &position.position_id,
                    &position.gnubg_match_id,
                    None,
                    Some(*board),
                )
                .await?;
            let best = candidates
                .first()
                .context("NeonGammon omitted the best checker move")?;
            let chosen = candidates
                .iter()
                .find(|c| &c.board == board)
                .context("NeonGammon omitted the submitted checker move")?;
            let name = engine
                .saved_version()
                .context("NeonGammon did not report its version")?;
            (
                name.to_owned(),
                plies,
                chosen.notation.clone(),
                best.notation.clone(),
                chosen.equity,
                best.equity,
            )
        }
        AnalysisEngine::TachiAi(engine) => {
            let (analysis, played) = engine
                .analyze_played(
                    &position.position_id,
                    &position.gnubg_match_id,
                    plies,
                    *board,
                )
                .await?;
            let best = &analysis.candidates[0];
            let chosen = &analysis.candidates[played];
            (
                analysis.engine.clone(),
                analysis.plies,
                chosen.notation.clone(),
                best.notation.clone(),
                chosen.equity,
                best.equity,
            )
        }
        AnalysisEngine::PureTd(engine) => {
            let (analysis, played) = engine
                .analyze_played(
                    &position.position_id,
                    &position.gnubg_match_id,
                    plies,
                    *board,
                )
                .await?;
            let best = &analysis.candidates[0];
            let chosen = &analysis.candidates[played];
            (
                analysis.engine.clone(),
                chosen.plies.unwrap_or(analysis.plies),
                chosen.notation.clone(),
                best.notation.clone(),
                chosen.equity,
                best.equity,
            )
        }
    };
    PracticeEvaluation::scored(
        &chosen,
        &best,
        chosen_eq,
        best_eq,
        PracticeProvenance::recomputed(name, depth),
        thresholds,
    )
    .context("Invalid checker evaluation")
}

/// The engine's cube equities and chances from the doubler's view, with the
/// engine name and depth that produced them.
async fn cube_equities(
    engine: AnalysisEngine,
    plies: i32,
    context: &CubeContext,
) -> Result<(String, i32, CubeEquities)> {
    engine
        .cube_equities(&context.position_id, &context.match_id, plies)
        .await
}

async fn fresh_cube(
    engine: AnalysisEngine,
    plies: i32,
    context: CubeContext,
    answer: CubeAnswer,
    thresholds: ErrorThresholds,
) -> Result<PracticeEvaluation> {
    let (name, depth, equities) = cube_equities(engine, plies, &context).await?;
    // Engines report the doubler's view; a response is graded from the taker's.
    let response = matches!(answer, CubeAnswer::Response(_));
    let sign = if response { -1.0 } else { 1.0 };
    let cube_evaluation = CubeEvaluation {
        unit: CubeEquityUnit::Cubeful,
        no_double: sign * equities.no_double,
        double_take: sign * equities.take,
        double_pass: sign * equities.pass,
        probabilities: if response {
            equities
                .probabilities
                .map(crate::engine::flip_probabilities)
        } else {
            equities.probabilities
        },
    };
    let (best, chosen_eq, best_eq) = answer.options(equities).context("Invalid cube options")?;
    let mut result = PracticeEvaluation::scored(
        answer.notation(),
        best,
        chosen_eq,
        best_eq,
        PracticeProvenance::recomputed(name, depth),
        thresholds,
    )
    .context("Invalid cube evaluation")?;
    result.cube_evaluation = Some(cube_evaluation);
    Ok(result)
}

pub(crate) async fn evaluate(
    state: &AppState,
    kind: &str,
    position: &Position,
    solution: SavedEvaluation<'_>,
    answer: &PracticeAnswer,
) -> ApiResult<PracticeEvaluation> {
    if kind != "checker" {
        require_cube_game(state, position).await?;
    }
    let checked = validate(kind, position, answer)?;
    if matches!(checked, CheckedAnswer::ForcedPass) {
        return Ok(PracticeEvaluation::forced_pass());
    }
    let thresholds = practice_thresholds(state).await?;
    if let Some(result) = stored_evaluation(position, &solution, &checked, thresholds) {
        return Ok(result);
    }
    evaluate_fresh(state, position, checked, None, thresholds).await
}

/// The deck supplies one categorical best action and no numerical equities.
/// Match equivalent checker plays by their legal after-board. Any alternative
/// is graded independently, including the local engine's own best action.
pub(crate) async fn evaluate_xg2anki(
    state: &AppState,
    kind: &str,
    position: &Position,
    rules: &crate::learning::Xg2AnkiContext,
    best: &str,
    answer: &PracticeAnswer,
) -> ApiResult<PracticeEvaluation> {
    let checked = validate(kind, position, answer)?;
    let agrees = match &checked {
        CheckedAnswer::Checker { board } => after_play(position, best).as_ref() == Some(board),
        CheckedAnswer::Cube { answer, .. } => answer.notation() == best,
        CheckedAnswer::ForcedPass => return Ok(PracticeEvaluation::forced_pass()),
    };
    if agrees {
        return Ok(PracticeEvaluation {
            verdict: PracticeVerdict::Best,
            chosen: best.into(),
            best: best.into(),
            chosen_equity: None,
            best_equity: None,
            equity_loss: 0.0,
            cube_evaluation: None,
            provenance: PracticeProvenance {
                kind: PracticeProvenanceKind::Stored,
                engine: Some("XG2Anki".into()),
                plies: None,
            },
        });
    }
    let thresholds = practice_thresholds(state).await?;
    let (plies, snapshot) = crate::settings::snapshot_for_practice(state).await?;
    if snapshot.engine_id != "neongammon" && xg2anki_needs_extended_cube_rules(position, rules)? {
        return Err(ApiError::invalid(
            "Select NeonGammon to evaluate this card’s imported cube cap or beaver setting",
        ));
    }
    with_practice_engine(state, Some((plies, snapshot)), |engine, plies| async move {
        let engine = match engine {
            AnalysisEngine::NeonGammon(native) => AnalysisEngine::NeonGammon(
                native.with_cube_rules(rules.beaver, rules.max_cube_value),
            ),
            selected => selected,
        };
        let engine = engine.for_checker_rules(
            position.cube_enabled.unwrap_or(true),
            &position.gnubg_match_id,
        )?;
        match checked {
            CheckedAnswer::Checker { board } => {
                fresh_checker(engine, plies, position, &board, thresholds).await
            }
            CheckedAnswer::Cube { context, answer } => {
                fresh_cube(engine, plies, context, answer, thresholds).await
            }
            CheckedAnswer::ForcedPass => Ok(PracticeEvaluation::forced_pass()),
        }
    })
    .await
}

fn xg2anki_needs_extended_cube_rules(
    position: &Position,
    rules: &crate::learning::Xg2AnkiContext,
) -> ApiResult<bool> {
    use crate::backgammon::ids::{Field, MatchId};

    if position.cube_enabled == Some(false) {
        return Ok(false);
    }
    let id = MatchId::decode(&position.gnubg_match_id)
        .ok_or_else(|| ApiError::invalid("This question has no valid match context"))?;
    let length = id.get(Field::LENGTH);
    let largest_away = length - id.get(Field::SCORE_0).min(id.get(Field::SCORE_1));
    // Once the cube covers both players' away scores it is already dead.
    // In money play an explicit XG cap can always affect future doubles.
    Ok(id.get(Field::CRAWFORD) == 0
        && (rules.beaver || length == 0 || rules.max_cube_value < largest_away))
}

/// Grade an answer with a fresh evaluation by the practice engine, for
/// exercises without a saved solution.
pub(crate) async fn evaluate_now(
    state: &AppState,
    kind: &str,
    position: &Position,
    answer: &PracticeAnswer,
) -> ApiResult<PracticeEvaluation> {
    let checked = validate(kind, position, answer)?;
    if matches!(checked, CheckedAnswer::ForcedPass) {
        return Ok(PracticeEvaluation::forced_pass());
    }
    let thresholds = practice_thresholds(state).await?;
    evaluate_fresh(state, position, checked, None, thresholds).await
}

pub(crate) async fn evaluate_with_snapshot(
    state: &AppState,
    kind: &str,
    position: &Position,
    answer: &PracticeAnswer,
    snapshot: (i32, crate::settings::EngineSnapshot),
) -> ApiResult<PracticeEvaluation> {
    let checked = validate(kind, position, answer)?;
    let thresholds = practice_thresholds(state).await?;
    evaluate_fresh(state, position, checked, Some(snapshot), thresholds).await
}

/// The error thresholds of **Settings → Analysis**, which also decide when a
/// practice answer counts as an error.
pub(crate) async fn practice_thresholds(state: &AppState) -> Result<ErrorThresholds> {
    state
        .library()
        .read(|db| Ok(crate::configuration::sqlite::error_thresholds(db)?))
        .await
}

async fn practice_cube_enabled(state: &AppState, position: &Position) -> ApiResult<bool> {
    let rule =
        { crate::store::matches_sqlite::evaluation_cube_rule(state.library(), position).await? };
    rule.native_cube_enabled()
        .map_err(|error| ApiError::invalid(error.to_string()))
}

async fn evaluate_fresh(
    state: &AppState,
    position: &Position,
    checked: CheckedAnswer,
    snapshot: Option<(i32, crate::settings::EngineSnapshot)>,
    thresholds: ErrorThresholds,
) -> ApiResult<PracticeEvaluation> {
    let cube_enabled = practice_cube_enabled(state, position).await?;
    if matches!(checked, CheckedAnswer::Cube { .. }) && !cube_enabled {
        return Err(ApiError::invalid(
            "The game was played without the doubling cube",
        ));
    }
    with_practice_engine(state, snapshot, |engine, plies| async move {
        let engine = engine.for_checker_rules(cube_enabled, &position.gnubg_match_id)?;
        match checked {
            CheckedAnswer::Checker { board } => {
                fresh_checker(engine, plies, position, &board, thresholds).await
            }
            CheckedAnswer::Cube { context, answer } => {
                fresh_cube(engine, plies, context, answer, thresholds).await
            }
            CheckedAnswer::ForcedPass => Ok(PracticeEvaluation::forced_pass()),
        }
    })
    .await
}

pub(crate) async fn require_cube_game(state: &AppState, position: &Position) -> ApiResult<()> {
    if practice_cube_enabled(state, position).await? {
        Ok(())
    } else {
        Err(ApiError::invalid(
            "The game was played without the doubling cube",
        ))
    }
}

/// Cubeless chances of a saved cube decision, for the player who decides.
#[derive(Debug, Serialize)]
pub struct CubeChances {
    pub engine: String,
    pub plies: i32,
    /// Win, gammon and backgammon chances, then the three losing chances.
    pub probabilities: [f64; 6],
}

/// Evaluate one cube decision now with the practice engine. Older analyses
/// were saved without chances; this adds them without changing that analysis.
pub(crate) async fn cube_chances(
    state: &AppState,
    position: &Position,
    response: bool,
) -> ApiResult<CubeChances> {
    require_cube_game(state, position).await?;
    let context = practice::cube_context(position, response)
        .map_err(|_| ApiError::invalid("The position does not permit this cube decision"))?;
    with_practice_engine(state, None, |engine, plies| async move {
        let (engine, plies, equities) = cube_equities(engine, plies, &context).await?;
        let chances = equities
            .probabilities
            .context("The engine did not report winning chances")?;
        Ok(CubeChances {
            engine,
            plies,
            // Engines report the doubler's view; a response belongs to the taker.
            probabilities: if response {
                crate::engine::flip_probabilities(chances)
            } else {
                chances
            },
        })
    })
    .await
}

/// Run one on-demand evaluation: one at a time, bounded in time, with the
/// engine and depth of the practice profile unless a snapshot is given.
async fn with_practice_engine<T, F, Fut>(
    state: &AppState,
    snapshot: Option<(i32, crate::settings::EngineSnapshot)>,
    work: F,
) -> ApiResult<T>
where
    F: FnOnce(AnalysisEngine, i32) -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    let _permit = state.practice_evaluation.try_lock().map_err(|_| {
        ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "An exercise is already being evaluated; try again".into(),
        )
    })?;
    let result = tokio::time::timeout(
        Duration::from_secs(15),
        crate::engine::with_shared_access(async {
            let (plies, snapshot) = match snapshot {
                Some(snapshot) => snapshot,
                None => crate::settings::snapshot_for_practice(state).await?,
            };
            work(snapshot.engine()?.interactive(), plies).await
        }),
    )
    .await
    .map_err(|_| {
        ApiError(
            StatusCode::GATEWAY_TIMEOUT,
            "Exercise evaluation timed out; try again".into(),
        )
    })?;
    result.map_err(|error| {
        tracing::warn!(%error, "Could not evaluate study answer");
        ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "Exercise evaluation is unavailable".into(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::Engine, engines::NeonGammonEngine, practice::tests::position};
    use std::time::Instant;

    #[test]
    fn evaluation_uses_the_configured_error_threshold_and_rejects_incompatible_values() {
        let score = |chosen, best, thresholds| {
            PracticeEvaluation::scored(
                "choice",
                "best",
                chosen,
                best,
                PracticeProvenance::recomputed("Reference".into(), 2),
                thresholds,
            )
        };
        let verdict = |loss: f64, thresholds| score(0.3, 0.3 + loss, thresholds).unwrap().verdict;

        // Defaults: an error starts at 0.020, inclusive.
        let defaults = ErrorThresholds::default();
        assert_eq!(defaults.error, 0.02);
        assert_eq!(verdict(0.0, defaults), PracticeVerdict::Best);
        assert_eq!(verdict(0.006, defaults), PracticeVerdict::Playable);
        assert_eq!(verdict(0.019999, defaults), PracticeVerdict::Playable);
        assert_eq!(verdict(0.020, defaults), PracticeVerdict::Error);
        assert_eq!(verdict(0.039, defaults), PracticeVerdict::Error);

        // A stricter or looser saved setting moves the boundary with it.
        let custom = ErrorThresholds {
            questionable: 0.01,
            error: 0.05,
            blunder: 0.1,
            large_blunder: 0.2,
        };
        assert!(custom.valid());
        assert_eq!(verdict(0.049999, custom), PracticeVerdict::Playable);
        assert_eq!(verdict(0.050, custom), PracticeVerdict::Error);

        assert!(score(0.400, 0.340000, defaults).is_none());
        assert!(score(f64::NAN, 0.340000, defaults).is_none());
    }

    #[test]
    fn xg2anki_standard_match_rules_can_use_the_selected_engine() {
        let mut question = position(0, [3, 1]);
        let mut rules = crate::learning::Xg2AnkiContext {
            xgid: String::new(),
            beaver: false,
            max_cube_value: 256,
        };
        question.gnubg_match_id =
            crate::backgammon::ids::match_id(7, [2, 4], 1, 3, false, false, 0, [3, 1]);
        assert!(!xg2anki_needs_extended_cube_rules(&question, &rules).unwrap());
        rules.max_cube_value = 4;
        assert!(xg2anki_needs_extended_cube_rules(&question, &rules).unwrap());
        question.gnubg_match_id =
            crate::backgammon::ids::match_id(0, [0, 0], 1, 3, false, false, 0, [3, 1]);
        assert!(xg2anki_needs_extended_cube_rules(&question, &rules).unwrap());
        question.cube_enabled = Some(false);
        assert!(!xg2anki_needs_extended_cube_rules(&question, &rules).unwrap());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn neongammon_study_answers_do_not_wait_for_a_game_analysis() {
        let library =
            crate::library::test_support::OnLibrary::open("/missing/gnubg", |state| state).await;
        let state = library.facade.state();
        let snapshot = crate::engines::unstartable_engine(2);
        let analysis = crate::engines::hold_general_worker().await;
        let start = Instant::now();
        let answer = with_practice_engine(state, Some((2, snapshot)), |engine, plies| async move {
            let checker = position(0, [3, 1]);
            let board = after_play(&checker, "8/5 6/5").unwrap();
            fresh_checker(engine, plies, &checker, &board, ErrorThresholds::default()).await
        })
        .await;
        drop(analysis);
        // It reached its own worker, which this profile cannot start.
        assert_eq!(answer.err().unwrap().0, StatusCode::SERVICE_UNAVAILABLE);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn puretd_four_ply_practice_records_checker_and_cube_depths() {
        use crate::engines::{PureTdEngine, PureTdSnapshot};
        if PureTdSnapshot::installed().await.is_none() {
            return;
        }
        let engine =
            AnalysisEngine::PureTd(PureTdEngine::new(PureTdSnapshot::probe(2).await.unwrap()));
        let checker = position(0, [3, 1]);
        let board = after_play(&checker, "8/5 6/5").unwrap();
        let mut equities = Vec::new();
        for plies in [3, 4] {
            let result = fresh_checker(
                engine.clone(),
                plies,
                &checker,
                &board,
                ErrorThresholds::default(),
            )
            .await
            .unwrap();
            assert_eq!(result.provenance.plies, Some(3));
            equities.push(result.chosen_equity.unwrap());
        }
        assert_eq!(equities[0], equities[1]);
        let result = fresh_cube(
            engine,
            4,
            practice::cube_context(&position(1, [0, 0]), true).unwrap(),
            CubeAnswer::Response(CubeResponseAction::Drop),
            ErrorThresholds::default(),
        )
        .await
        .unwrap();
        assert_eq!(result.provenance.plies, Some(4));
    }

    async fn native_checker_and_cube(engine: AnalysisEngine) {
        let checker = position(0, [3, 1]);
        let low_ranked = after_play(&checker, "8/7 8/5").unwrap();
        let initial = engine
            .analyze(&checker.position_id, &checker.gnubg_match_id, 2, None)
            .await
            .unwrap();
        assert!(
            initial
                .candidates
                .iter()
                .take(5)
                .all(|c| after_play(&checker, &c.notation) != Some(low_ranked))
        );
        let start = Instant::now();
        let defaults = ErrorThresholds::default();
        let result = fresh_checker(engine.clone(), 2, &checker, &low_ranked, defaults)
            .await
            .unwrap();
        assert_eq!(result.verdict, PracticeVerdict::Error);
        println!(
            "{} 2-ply checker: {:?}",
            result.provenance.engine.as_deref().unwrap(),
            start.elapsed()
        );
        assert_eq!(after_play(&checker, &result.chosen), Some(low_ranked));
        assert_eq!(
            after_play(&checker, &result.best),
            after_play(&checker, "8/5 6/5")
        );
        assert!(result.equity_loss > 0.25);

        // The saved card encodes the responder, with a cube of 2 before the offer.
        let response = position(1, [0, 0]);
        let start = Instant::now();
        let result = fresh_cube(
            engine.clone(),
            2,
            practice::cube_context(&response, true).unwrap(),
            CubeAnswer::Response(CubeResponseAction::Drop),
            defaults,
        )
        .await
        .unwrap();
        println!(
            "{} 2-ply cube response: {:?}",
            result.provenance.engine.as_deref().unwrap(),
            start.elapsed()
        );
        assert_eq!(result.best, "take");
        assert!((result.chosen_equity.unwrap() + 1.0).abs() < 0.000001);
        assert!(result.equity_loss > 0.50);

        let offer = position(0, [0, 0]);
        let result = fresh_cube(
            engine,
            2,
            practice::cube_context(&offer, false).unwrap(),
            CubeAnswer::Offer(CubeOfferAction::Double),
            defaults,
        )
        .await
        .unwrap();
        assert_eq!(result.best, "no double");
        assert!(result.equity_loss > 0.04);
    }

    #[tokio::test]
    #[ignore = "requires a native GNUbg installation"]
    async fn native_gnubg_grades_checker_offer_and_response() {
        let path = std::env::var("GNUBG_BIN").unwrap_or_else(|_| "gnubg".into());
        native_checker_and_cube(AnalysisEngine::Gnubg(Engine::new(path))).await;
    }

    #[tokio::test]
    #[ignore = "requires a locked native NeonGammon installation"]
    async fn native_neongammon_grades_checker_offer_and_response() {
        let profile = NeonGammonEngine::probe(2, 2).await.unwrap();
        native_checker_and_cube(AnalysisEngine::NeonGammon(
            NeonGammonEngine::new(profile).unwrap(),
        ))
        .await;
    }
}
