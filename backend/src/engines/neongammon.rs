use super::process::{
    self, CheckerRequest, CubeRequest, OpponentCheckerRequest, OpponentCubeRequest, Request,
    ResignationRequest, Response,
};
use super::{EngineCost, EngineId, VerifiedBatch, context};
use crate::engine::{Analysis, Candidate};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// The repository and revision of the NeonGammon release the engine
/// reproduces.
const REPOSITORY: &str = "HendrikReh/neongammon";
const REVISION: &str = "4433ebe17ac9bf73a24a20a964ca0ec5c3d98d2f";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NeonGammonSnapshot {
    pub package_version: String,
    pub artifact_fingerprint: String,
    pub threads: u32,
    pub plies: i32,
    /// Cubeless evaluation for cubeless money duels; absent means cubeful.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cubeless: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct RolloutEvaluation {
    pub trials: u32,
    pub equities: Vec<f64>,
    pub errors: Vec<Option<f64>>,
    pub probabilities: Vec<f64>,
}

#[derive(Clone, Debug)]
pub(crate) struct NeonGammonRolloutRequest {
    pub checker: bool,
    pub board: [i32; 26],
    pub context: context::Context,
    pub cube_enabled: bool,
    pub beaver: bool,
    pub max_cube_value: i32,
    pub decision_plies: i32,
    pub bearoff_db: bool,
    pub trials: u32,
    pub truncation_plies: i32,
    pub seed: u32,
}

#[derive(Debug, Serialize)]
pub struct EngineFork {
    pub repository: &'static str,
    pub revision: &'static str,
}

impl NeonGammonSnapshot {
    /// The native engine's profile at `plies` with the pinned assets, before
    /// any check: what a verified probe of intact assets records.
    pub fn native(plies: i32, threads: u32) -> Self {
        Self {
            package_version: super::native::PACKAGE_VERSION.into(),
            artifact_fingerprint: super::native::pinned_fingerprint().into(),
            threads,
            plies,
            cubeless: false,
        }
    }

    /// Only new profiles consult the opt-in. Saved jobs always resolve by version.
    pub(crate) fn selected(plies: i32, threads: u32) -> Result<Self> {
        let model =
            std::env::var_os("NEONDOJO_NEONGAMMON_MODEL").unwrap_or_else(|| "stage11r".into());
        Self::for_model(plies, threads, model.to_str())
    }

    fn for_model(plies: i32, threads: u32, model: Option<&str>) -> Result<Self> {
        if model == Some("stage11r") {
            return Ok(Self::native(plies, threads));
        }
        let variant = super::native::STAGE12_MODELS
            .iter()
            .find(|m| Some(m.name) == model)
            .ok_or_else(|| anyhow::anyhow!("Unknown NEONDOJO_NEONGAMMON_MODEL {model:?}"))?;
        Ok(Self {
            package_version: variant.version.into(),
            artifact_fingerprint: variant.fingerprint().into(),
            ..Self::native(plies, threads)
        })
    }

    pub(crate) fn engine_id(&self) -> EngineId {
        EngineId::NeonGammonNative
    }

    /// Whether the profile matches a pinned version and its exact asset set.
    pub fn has_verified_release_fingerprint(&self) -> bool {
        match self.package_version.as_str() {
            super::native::PACKAGE_VERSION => {
                self.artifact_fingerprint == super::native::pinned_fingerprint()
            }
            version => super::native::Stage12::by_version(version)
                .is_some_and(|model| self.artifact_fingerprint == model.fingerprint()),
        }
    }

    pub(crate) fn describe(&self, cube_mode: &str) -> String {
        let verified_suffix = if self.has_verified_release_fingerprint() {
            ""
        } else {
            "; unverified fingerprint"
        };
        format!(
            "{} {}; model {}; {}ply {}; threads {}{}",
            self.engine_id().display_name(),
            self.package_version,
            self.artifact_fingerprint,
            self.plies,
            cube_mode,
            self.threads,
            verified_suffix,
        )
    }

    pub(crate) fn supports_rollouts(&self) -> bool {
        self.has_verified_release_fingerprint()
    }

    /// The release a verified profile reproduces.
    pub fn known_fork(&self) -> Option<EngineFork> {
        (self.package_version == super::native::PACKAGE_VERSION
            && self.has_verified_release_fingerprint())
        .then_some(EngineFork {
            repository: REPOSITORY,
            revision: REVISION,
        })
    }
}

/// Named opponent presets backed by the calibrated NeonGammon policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NeonGammonDifficulty {
    Beginner,
    Casual,
    Intermediate,
    FullStrength,
}

impl NeonGammonDifficulty {
    /// Checker depth required by this preset in a new match.
    pub fn checker_plies(self) -> i32 {
        match self {
            Self::FullStrength => 3,
            _ => 1,
        }
    }

    pub(crate) fn accepts_checker_plies(self, plies: i32) -> bool {
        plies == self.checker_plies()
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct NeonGammonOpponentCube {
    pub should_double: bool,
    pub should_take: bool,
}

/// Which checker candidates the engine must search at the profile depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CheckerScope {
    /// The engine's own selection, which may prune weaker candidates.
    Searched,
    /// The engine's selection plus the played move.
    Played([i32; 26]),
    /// Every legal move.
    AllLegal,
    /// The playing bot's selective 3-ply search over the two leading candidates.
    BotTopTwo,
}

#[derive(Clone)]
pub struct NeonGammonEngine {
    // Money-game rules which a GNUbg Match ID cannot encode.
    beaver: bool,
    max_cube_value: i32,
    pub(super) snapshot: NeonGammonSnapshot,
    pub(super) slot: process::Slot,
    pub(super) version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NeonGammonCheckerCandidate {
    pub board: [i32; 26],
    pub notation: String,
    pub equity: f64,
    pub probabilities: Vec<f64>,
}

/// All equities and probabilities are from the ORIGINAL doubler/on-roll player.
/// Take/drop response decisions negate take/pass; never reevaluate a flipped board.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NeonGammonCubeEvaluation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jacoby_cash: Option<crate::match_analysis::JacobyCash>,
    pub no_double: f64,
    pub take: f64,
    pub pass: f64,
    pub probabilities: Vec<f64>,
}

/// Equities used for play in the doubler's perspective. An optional Stage 12
/// offer review can replace the fixed-depth equities for that action.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NeonGammonCubeDecision {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jacoby_cash: Option<crate::match_analysis::JacobyCash>,
    pub no_double: f64,
    pub take: f64,
    pub pass: f64,
}

impl NeonGammonCubeEvaluation {
    pub fn should_double(&self) -> bool {
        crate::match_analysis::recommend_double(
            self.no_double,
            self.take,
            self.pass,
            self.jacoby_cash,
        )
    }
}

impl NeonGammonCubeDecision {
    pub fn should_double(&self) -> bool {
        crate::match_analysis::recommend_double(
            self.no_double,
            self.take,
            self.pass,
            self.jacoby_cash,
        )
    }

    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            [self.no_double, self.take, self.pass]
                .iter()
                .all(|equity| equity.is_finite()),
            "Invalid NeonGammon cube decision"
        );
        Ok(())
    }
}

/// Which part of a cube evaluation the engine computes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CubeScope {
    /// Equities and the cubeless probabilities.
    Evaluation,
    /// Equities only.
    Decision,
}

/// Whether a saved NeonGammon engine version names a cubeful profile at
/// `plies`, in the format [`NeonGammonEngine::new`] writes.
pub(crate) fn neongammon_version_has_cubeful_depth(version: &str, plies: i32) -> bool {
    version.starts_with("NeonGammon ") && version.contains(&format!("; {plies}ply cubeful;"))
}

pub(crate) fn valid_neongammon_depth(plies: i32) -> bool {
    (1..=4).contains(&plies)
}

fn valid_neongammon_threads(threads: u32) -> bool {
    i32::try_from(threads).is_ok_and(|threads| threads >= EngineId::NeonGammonNative.min_threads())
}

/// What benchmarks and engine lists name as the native engine's executable.
pub(crate) const NATIVE_BINARY: &str = "NeonGammon";

impl NeonGammonEngine {
    pub fn new(snapshot: NeonGammonSnapshot) -> Result<Self> {
        ensure!(
            valid_neongammon_depth(snapshot.plies) && valid_neongammon_threads(snapshot.threads),
            "Unsupported NeonGammon depth or thread count"
        );
        ensure!(
            snapshot.package_version == super::native::PACKAGE_VERSION
                || super::native::Stage12::by_version(&snapshot.package_version).is_some(),
            "Unsupported NeonGammon package version"
        );
        ensure!(
            snapshot.artifact_fingerprint.len() == 64
                && snapshot
                    .artifact_fingerprint
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit()),
            "Invalid NeonGammon artifact fingerprint"
        );
        if !snapshot.has_verified_release_fingerprint() {
            tracing::warn!(
                package_version = %snapshot.package_version,
                artifact_fingerprint = %snapshot.artifact_fingerprint,
                "NeonGammon profile does not name the pinned assets"
            );
        }
        let version = snapshot.describe(if snapshot.cubeless {
            "cubeless"
        } else {
            "cubeful"
        });
        Ok(Self {
            snapshot,
            version,
            beaver: false,
            max_cube_value: 0,
            slot: process::Slot::General,
        })
    }

    pub(crate) fn with_cube_rules(mut self, beaver: bool, max_cube_value: i32) -> Self {
        self.beaver = beaver;
        self.max_cube_value = max_cube_value;
        self
    }

    pub fn has_verified_release_fingerprint(&self) -> bool {
        self.snapshot.has_verified_release_fingerprint()
    }

    pub(super) fn for_cubeless_checker(&self, money_without_jacoby: bool) -> Result<Self> {
        ensure!(
            money_without_jacoby,
            "NeonGammon cubeless checker evaluation requires money play without Jacoby"
        );
        let mut snapshot = self.snapshot.clone();
        snapshot.cubeless = true;
        let mut engine = Self::new(snapshot)?;
        engine.slot = self.slot;
        Ok(engine)
    }

    pub(crate) fn for_play(snapshot: NeonGammonSnapshot) -> Result<Self> {
        let mut engine = Self::new(snapshot)?;
        engine.slot = process::Slot::Play;
        Ok(engine)
    }

    pub(crate) async fn warm_play(&self) -> Result<()> {
        process::warm_play(&self.snapshot).await
    }

    pub(crate) async fn rollout<F, Fut>(
        &self,
        request: NeonGammonRolloutRequest,
        progress: F,
    ) -> Result<RolloutEvaluation>
    where
        F: FnMut(u32) -> Fut,
        Fut: std::future::Future<Output = Result<()>>,
    {
        process::rollout(&self.snapshot, request, progress).await
    }

    pub fn snapshot(&self) -> &NeonGammonSnapshot {
        &self.snapshot
    }

    /// The verified profile at `plies`: the bundled assets checked and the
    /// opening played.
    pub async fn probe(plies: i32, threads: u32) -> Result<NeonGammonSnapshot> {
        ensure!(
            valid_neongammon_depth(plies),
            "Unsupported NeonGammon depth"
        );
        ensure!(
            valid_neongammon_threads(threads),
            "Unsupported NeonGammon thread count"
        );
        let mut snapshot = NeonGammonSnapshot {
            artifact_fingerprint: String::new(),
            ..NeonGammonSnapshot::selected(plies, threads)?
        };
        let identity = process::probe(&snapshot).await?;
        snapshot.artifact_fingerprint = identity.artifact_fingerprint;
        Self::new(snapshot.clone())?;
        Ok(snapshot)
    }

    pub fn binary(&self) -> &str {
        NATIVE_BINARY
    }

    pub fn saved_version(&self) -> Option<&str> {
        Some(&self.version)
    }

    /// Checks in an isolated runtime that this exact profile still runs and
    /// matches its saved identity.
    pub(crate) async fn verify(&self) -> Result<String> {
        let identity = process::probe(&self.snapshot).await?;
        process::validate_identity(&self.snapshot, &identity)?;
        Ok(self.version.clone())
    }

    pub async fn restart(&self) -> Result<()> {
        process::restart(&self.snapshot).await
    }

    pub async fn version(&self) -> Result<String> {
        process::request(
            &self.snapshot,
            Request::Identity,
            Duration::from_secs(120),
            self.slot,
        )
        .await?;
        Ok(self.version.clone())
    }

    pub(super) fn check_depth(&self, plies: i32) -> Result<()> {
        ensure!(
            plies == self.snapshot.plies,
            "Requested depth differs from immutable NeonGammon profile"
        );
        Ok(())
    }

    pub async fn checker_boards(
        &self,
        position_id: &str,
        match_id: &str,
        dice: Option<[i32; 2]>,
        force_board: Option<[i32; 26]>,
    ) -> Result<Vec<NeonGammonCheckerCandidate>> {
        Ok(self
            .checker_boards_costed(position_id, match_id, dice, force_board)
            .await?
            .0)
    }

    /// Every legal checker play at the profile depth, for hints that rate any
    /// move. Plain requests may omit candidates the engine's filter pruned.
    pub async fn all_legal_checker_boards(
        &self,
        position_id: &str,
        match_id: &str,
    ) -> Result<Vec<NeonGammonCheckerCandidate>> {
        Ok(self
            .checker_boards_scoped(position_id, match_id, None, CheckerScope::AllLegal, None)
            .await?
            .0)
    }

    /// Checker candidates plus the engine cost the worker measured for them.
    pub async fn checker_boards_costed(
        &self,
        position_id: &str,
        match_id: &str,
        dice: Option<[i32; 2]>,
        force_board: Option<[i32; 26]>,
    ) -> Result<(Vec<NeonGammonCheckerCandidate>, Option<EngineCost>)> {
        let scope = force_board.map_or(CheckerScope::Searched, CheckerScope::Played);
        self.checker_boards_scoped(position_id, match_id, dice, scope, None)
            .await
    }

    pub(crate) async fn play_checker_boards(
        &self,
        position_id: &str,
        match_id: &str,
        top_two: bool,
        batch: Option<&mut VerifiedBatch<'_>>,
    ) -> Result<(Vec<NeonGammonCheckerCandidate>, Option<EngineCost>)> {
        let scope = if top_two {
            CheckerScope::BotTopTwo
        } else {
            CheckerScope::Searched
        };
        self.checker_boards_scoped(position_id, match_id, None, scope, batch)
            .await
    }

    async fn checker_boards_scoped(
        &self,
        position_id: &str,
        match_id: &str,
        dice: Option<[i32; 2]>,
        scope: CheckerScope,
        batch: Option<&mut VerifiedBatch<'_>>,
    ) -> Result<(Vec<NeonGammonCheckerCandidate>, Option<EngineCost>)> {
        let (mut request, player) = Self::checker_request(position_id, match_id, dice, scope)?;
        request.context.beaver = self.beaver;
        request.context.max_cube_value = self.max_cube_value;
        let (response, cost) = self
            .scoped_request(Request::Checker(request), batch)
            .await?;
        let Response::Checker(candidates) = response else {
            anyhow::bail!("Unexpected NeonGammon checker response");
        };
        Ok((Self::absolute_candidates(candidates, player)?, cost))
    }

    pub(super) fn checker_request(
        position_id: &str,
        match_id: &str,
        dice: Option<[i32; 2]>,
        scope: CheckerScope,
    ) -> Result<(CheckerRequest, i32)> {
        let context = context::Context::decode(match_id)?;
        ensure!(
            !context.pending_double,
            "Cannot play checkers before cube response"
        );
        let board = context.board(position_id, match_id)?;
        let dice = dice.unwrap_or(context.dice);
        ensure!(
            dice.iter().all(|die| (1..=6).contains(die)),
            "Invalid checker dice"
        );
        let scope = match scope {
            CheckerScope::Played(played) => {
                CheckerScope::Played(context::to_neongammon(&played, context.player))
            }
            other => other,
        };
        let player = context.player;
        Ok((
            CheckerRequest {
                board,
                dice,
                context,
                scope,
            },
            player,
        ))
    }

    // The transport has already checked probability nesting, forced moves and
    // forced-pass legality for this exact row before releasing the worker.
    pub(super) fn absolute_candidates(
        mut candidates: Vec<NeonGammonCheckerCandidate>,
        player: i32,
    ) -> Result<Vec<NeonGammonCheckerCandidate>> {
        for candidate in &mut candidates {
            if candidate.notation.is_empty() {
                candidate.notation = "Cannot move".into();
            }
            candidate.board = context::from_neongammon(&candidate.board, player)?;
        }
        candidates.sort_by(|a, b| b.equity.total_cmp(&a.equity));
        Ok(candidates)
    }

    pub(crate) async fn opponent_checker_board(
        &self,
        position_id: &str,
        match_id: &str,
        difficulty: NeonGammonDifficulty,
        seed: u64,
    ) -> Result<[i32; 26]> {
        let context = context::Context::decode(match_id)?;
        ensure!(
            !context.pending_double,
            "Cannot play checkers before cube response"
        );
        let board = context.board(position_id, match_id)?;
        let player = context.player;
        let dice = context.dice;
        let (response, _) = self
            .request_costed(Request::OpponentChecker(OpponentCheckerRequest {
                board,
                dice,
                context,
                difficulty,
                seed,
            }))
            .await?;
        let Response::OpponentChecker(chosen) = response else {
            anyhow::bail!("Unexpected NeonGammon opponent checker response");
        };
        context::from_neongammon(&chosen, player)
    }

    pub(crate) async fn opponent_cube(
        &self,
        position_id: &str,
        match_id: &str,
        difficulty: NeonGammonDifficulty,
        seed: u64,
    ) -> Result<NeonGammonOpponentCube> {
        let context = self.cube_context(match_id)?;
        let board = context.board(position_id, match_id)?;
        let (response, _) = self
            .request_costed(Request::OpponentCube(OpponentCubeRequest {
                board,
                context,
                difficulty,
                seed,
            }))
            .await?;
        let Response::OpponentCube(decision) = response else {
            anyhow::bail!("Unexpected NeonGammon opponent cube response");
        };
        Ok(decision)
    }

    pub async fn analyze(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
        dice: Option<[i32; 2]>,
    ) -> Result<Analysis> {
        self.check_depth(plies)?;
        let candidates = self
            .checker_boards(position_id, match_id, dice, None)
            .await?;
        Ok(Analysis {
            engine: self.version.clone(),
            plies,
            cube_enabled: Some(!self.snapshot.cubeless),
            candidates: self.ranked_candidates(candidates),
        })
    }

    /// Evaluate the position once per roll inside one verified batch: the
    /// installation is verified before the first and after the last roll
    /// instead of around every roll, and no analysis is returned before the
    /// final check succeeds. Progress reports only the number of rolls done.
    pub async fn analyze_rolls<F>(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
        rolls: &[[i32; 2]],
        mut evaluated: impl FnMut(usize) -> F,
    ) -> Result<Vec<Analysis>>
    where
        F: std::future::Future<Output = Result<()>>,
    {
        self.check_depth(plies)?;
        crate::engine::with_shared_access(async {
            let mut batch = process::VerifiedBatch::begin(&self.snapshot).await?;
            let mut analyses = Vec::with_capacity(rolls.len());
            for chunk in rolls.chunks(self.chunk_size()) {
                let (rows, players): (Vec<_>, Vec<_>) = chunk
                    .iter()
                    .map(|&dice| {
                        Self::checker_request(
                            position_id,
                            match_id,
                            Some(dice),
                            CheckerScope::Searched,
                        )
                    })
                    .collect::<Result<Vec<_>>>()?
                    .into_iter()
                    .unzip();
                let results = self.evaluate_checker_rows(&rows, Some(&mut batch)).await?;
                for (row, player) in results.into_iter().zip(players) {
                    let candidates = Self::absolute_candidates(row, player)?;
                    analyses.push(Analysis {
                        engine: self.version.clone(),
                        plies,
                        cube_enabled: Some(!self.snapshot.cubeless),
                        candidates: self.ranked_candidates(candidates),
                    });
                    evaluated(analyses.len()).await?;
                }
            }
            batch.finish().await?;
            Ok(analyses)
        })
        .await
    }

    pub(super) fn ranked_candidates(
        &self,
        candidates: Vec<NeonGammonCheckerCandidate>,
    ) -> Vec<Candidate> {
        candidates
            .into_iter()
            .enumerate()
            .map(|(index, candidate)| Candidate {
                rank: index as i32 + 1,
                notation: candidate.notation,
                // MoveAnalysis contains the final board. The notation is
                // derived from it and does not describe a recorded engine path.
                path: None,
                equity: candidate.equity,
                probabilities: candidate.probabilities,
                plies: Some(self.snapshot.plies),
            })
            .collect()
    }

    pub async fn analyze_checker_choices(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
        forced_pass: bool,
    ) -> Result<Analysis> {
        let result = self.analyze(position_id, match_id, plies, None).await?;
        ensure!(
            !forced_pass
                || result.candidates.len() == 1 && result.candidates[0].notation == "Cannot move",
            "Expected a forced pass but NeonGammon returned playable moves"
        );
        Ok(result)
    }

    pub async fn accepts_resignation(
        &self,
        position_id: &str,
        match_id: &str,
        level: i32,
    ) -> Result<bool> {
        ensure!((1..=3).contains(&level), "Invalid resignation level");
        let context = context::Context::decode(match_id)?;
        ensure!(
            !context.pending_double,
            "Cannot resign with cube response pending"
        );
        let board = context.board(position_id, match_id)?;
        let dice = context.dice;
        let response = process::request(
            &self.snapshot,
            Request::Resignation(ResignationRequest {
                board,
                dice,
                context,
                level,
            }),
            Duration::from_secs(180),
            self.slot,
        )
        .await?;
        let Response::Resignation(res) = response else {
            anyhow::bail!("Unexpected NeonGammon resignation response");
        };
        Ok(res.accept)
    }

    pub(super) fn cube_context(&self, match_id: &str) -> Result<context::Context> {
        let mut context = context::Context::decode(match_id)?;
        context.beaver = self.beaver;
        context.max_cube_value = self.max_cube_value;
        Ok(context)
    }

    pub async fn cube(
        &self,
        position_id: &str,
        match_id: &str,
    ) -> Result<NeonGammonCubeEvaluation> {
        let context = self.cube_context(match_id)?;
        let board = context.board(position_id, match_id)?;
        let (response, _) = self
            .request_costed(Request::Cube(CubeRequest {
                board,
                context,
                scope: CubeScope::Evaluation,
            }))
            .await?;
        let Response::CubeEvaluation(cube) = response else {
            anyhow::bail!("Unexpected NeonGammon cube response");
        };
        Ok(cube)
    }

    /// The cube decision alone, plus the engine cost the worker measured for
    /// it. The equities equal [`Self::cube`]'s; this skips the second,
    /// cubeless search for probabilities, so use it whenever only the
    /// equities are compared.
    pub async fn cube_decision_costed(
        &self,
        position_id: &str,
        match_id: &str,
    ) -> Result<(NeonGammonCubeDecision, Option<EngineCost>)> {
        self.play_cube_decision(position_id, match_id, None).await
    }

    pub(crate) async fn play_cube_decision(
        &self,
        position_id: &str,
        match_id: &str,
        batch: Option<&mut VerifiedBatch<'_>>,
    ) -> Result<(NeonGammonCubeDecision, Option<EngineCost>)> {
        let context = self.cube_context(match_id)?;
        let board = context.board(position_id, match_id)?;
        let (response, cost) = self
            .scoped_request(
                Request::Cube(CubeRequest {
                    board,
                    context,
                    scope: CubeScope::Decision,
                }),
                batch,
            )
            .await?;
        let Response::CubeDecision(result) = response else {
            anyhow::bail!("Unexpected NeonGammon cube decision response");
        };
        result.validate()?;
        Ok((result, cost))
    }

    // Deep searches yield the shared worker thread budget more frequently.
    fn chunk_size(&self) -> usize {
        if self.snapshot.plies >= 3 { 4 } else { 64 }
    }

    pub(super) async fn evaluate_checker_rows(
        &self,
        rows: &[CheckerRequest],
        batch: Option<&mut VerifiedBatch<'_>>,
    ) -> Result<Vec<Vec<NeonGammonCheckerCandidate>>> {
        let mut results = Vec::with_capacity(rows.len());
        if let Some(batch) = batch {
            for chunk in rows.chunks(self.chunk_size()) {
                let (response, _) = batch
                    .request_costed(
                        Request::CheckerBatch(chunk.to_vec()),
                        Duration::from_secs(180 * chunk.len() as u64),
                    )
                    .await?;
                let Response::CheckerBatch(values) = response else {
                    anyhow::bail!("Invalid NeonGammon checker batch result");
                };
                results.extend(values);
            }
        } else {
            for row in rows {
                let (response, _) = self.request_costed(Request::Checker(row.clone())).await?;
                let Response::Checker(candidates) = response else {
                    anyhow::bail!("Invalid NeonGammon checker result");
                };
                results.push(candidates);
            }
        }
        Ok(results)
    }

    pub(super) async fn evaluate_cube_rows(
        &self,
        rows: &[CubeRequest],
        batch: Option<&mut VerifiedBatch<'_>>,
    ) -> Result<Vec<NeonGammonCubeEvaluation>> {
        let mut results = Vec::with_capacity(rows.len());
        if let Some(batch) = batch {
            for chunk in rows.chunks(self.chunk_size()) {
                let (response, _) = batch
                    .request_costed(
                        Request::CubeBatch(chunk.to_vec()),
                        Duration::from_secs(180 * chunk.len() as u64),
                    )
                    .await?;
                let Response::CubeBatch(values) = response else {
                    anyhow::bail!("Invalid NeonGammon cube batch result");
                };
                results.extend(values);
            }
        } else {
            for row in rows {
                let (response, _) = self.request_costed(Request::Cube(row.clone())).await?;
                let Response::CubeEvaluation(cube) = response else {
                    anyhow::bail!("Invalid NeonGammon cube result");
                };
                results.push(cube);
            }
        }
        Ok(results)
    }

    async fn scoped_request(
        &self,
        payload: Request,
        batch: Option<&mut VerifiedBatch<'_>>,
    ) -> Result<(Response, Option<EngineCost>)> {
        match batch {
            Some(batch) => {
                batch
                    .request_costed(payload, Duration::from_secs(180))
                    .await
            }
            None => self.request_costed(payload).await,
        }
    }

    async fn request_costed(&self, payload: Request) -> Result<(Response, Option<EngineCost>)> {
        process::request_costed(&self.snapshot, payload, Duration::from_secs(180), self.slot).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The stage11r networks and bearoff database are unchanged since 4.1.0.
    const PINNED: &str = "49c0ccc217b64782fcea6daa934d943f19c7e64043368534973e4ff0d3c8c1be";

    fn snapshot(artifact_fingerprint: &str) -> NeonGammonSnapshot {
        NeonGammonSnapshot {
            artifact_fingerprint: artifact_fingerprint.into(),
            ..NeonGammonSnapshot::native(2, 4)
        }
    }

    #[test]
    fn stage12_has_an_independent_pinned_profile() {
        let old = NeonGammonSnapshot::native(1, 2);
        let new = NeonGammonSnapshot::for_model(1, 2, Some("stage12")).unwrap();
        assert_ne!(old.artifact_fingerprint, new.artifact_fingerprint);
        assert_ne!(old.package_version, new.package_version);
        assert!(new.supports_rollouts());
        assert!(new.known_fork().is_none());
        assert!(
            NeonGammonEngine::new(new.clone())
                .unwrap()
                .saved_version()
                .unwrap()
                .contains("stage12")
        );
        let mixed = NeonGammonSnapshot {
            artifact_fingerprint: old.artifact_fingerprint,
            ..new
        };
        assert!(!mixed.supports_rollouts());
        assert!(NeonGammonSnapshot::for_model(1, 2, Some("stage13")).is_err());
    }

    #[tokio::test]
    #[ignore = "requires pinned Stage 12 assets and searches through 4-ply"]
    async fn cash_agrees_across_play_and_analysis_at_each_depth() -> Result<()> {
        // Generated live-cube game 444, turn 5. The original 1-ply model plays on.
        let (_, _, events) = crate::import::sgf::parse_sgf_events(concat!(
            "(;GM[6]FF[4]MI[length:0][game:0][ws:0][bs:0]RU[Jacoby]",
            ";W[64xttn];B[11qrqrstst];W[51xwni];B[66agaglrqw];W[66];B[double];W[take];B[32rttw])"
        ))?;
        let offer = events.iter().find(|e| e.notation == "Double").unwrap();
        let (pid, mid) = (&offer.position_id, &offer.match_id);
        for depth in 1..=4 {
            let original =
                NeonGammonEngine::new(NeonGammonSnapshot::for_model(depth, 2, Some("stage12"))?)?;
            let profile = NeonGammonSnapshot::for_model(depth, 2, Some("stage12-cash"))?;
            let bot = NeonGammonEngine::for_play(profile.clone())?;
            let analysis = NeonGammonEngine::new(profile)?;
            let baseline = original.cube_decision_costed(pid, mid).await?.0;
            let decision = bot.cube_decision_costed(pid, mid).await?.0;
            let review = analysis.cube(pid, mid).await?;
            assert_eq!(decision.should_double(), review.should_double());
            assert_eq!(decision.no_double, review.no_double);
            assert_eq!((decision.take, decision.pass), (review.take, review.pass));
            assert_eq!(
                (decision.take, decision.pass),
                (baseline.take, baseline.pass)
            );
            assert_eq!(decision.jacoby_cash.is_some(), depth == 1);
            assert_eq!(review.jacoby_cash.is_some(), depth == 1);
            if depth == 1 {
                assert!(!baseline.should_double() && decision.should_double());
                assert_eq!(
                    review.jacoby_cash.unwrap().raw_no_double,
                    baseline.no_double
                );
            } else {
                assert_eq!(decision.no_double, baseline.no_double);
                assert_eq!(decision.should_double(), baseline.should_double());
            }
        }
        Ok(())
    }

    #[test]
    fn cash_profile_preserves_the_original_version_and_weights() {
        let baseline = NeonGammonSnapshot::for_model(1, 2, Some("stage12")).unwrap();
        let cash = NeonGammonSnapshot::for_model(1, 2, Some("stage12-cash")).unwrap();
        assert_eq!(cash.artifact_fingerprint, baseline.artifact_fingerprint);
        assert_eq!(baseline.package_version, "5.0.0+stage12.1");
        assert_ne!(cash.package_version, baseline.package_version);
        let saved = serde_json::to_value(&cash).unwrap();
        let restored: NeonGammonSnapshot = serde_json::from_value(saved).unwrap();
        assert_eq!(cash, restored);
        assert!(restored.has_verified_release_fingerprint());
        assert_eq!(NeonGammonSnapshot::native(1, 2).package_version, "5.0.0");
    }

    #[test]
    fn snake_profiles_preserve_weights_and_offer_policy_independently() {
        let mut versions = std::collections::HashSet::new();
        let models = [
            "stage12",
            "stage12-check",
            "stage12-snake-v2",
            "stage12-snake-v2-check",
            "stage12-snake-v3",
            "stage12-snake-v3-check",
            "stage12-snake-v4",
            "stage12-snake-v4-check",
            "stage12-snake-v5",
            "stage12-snake-v5-check",
        ];
        let profiles =
            models.map(|model| NeonGammonSnapshot::for_model(2, 4, Some(model)).unwrap());
        for p in &profiles {
            assert!(versions.insert(p.package_version.clone()));
            assert!(p.has_verified_release_fingerprint());
            assert!(NeonGammonEngine::new(p.clone()).is_ok());
        }
        let mut weights = std::collections::HashSet::new();
        for [plain, checked] in profiles.as_chunks::<2>().0 {
            assert_eq!(plain.artifact_fingerprint, checked.artifact_fingerprint);
            assert!(weights.insert(plain.artifact_fingerprint.clone()));
        }
        let mut mixed = profiles[5].clone();
        mixed.artifact_fingerprint = profiles[0].artifact_fingerprint.clone();
        assert!(!mixed.has_verified_release_fingerprint());
    }

    #[test]
    #[ignore = "requires both pinned engines and the external Snake v2 checkpoint"]
    fn snake_review_vetoes_only_play_offers() {
        use super::super::native::Runtime;
        use neongammon_engine::CubeOwner;
        let board = [
            0, 0, 0, -1, 0, 0, 0, 0, 0, 1, 1, 2, 3, 2, 2, 2, 2, 0, 0, 0, 0, 0, -6, -6, -2, 0,
        ];
        let context = context::Context {
            cube_value: 1,
            cube_owner: CubeOwner::Centered,
            away1: 0,
            away2: 0,
            is_crawford: false,
            jacoby: true,
            player: 0,
            dice: [0; 2],
            pending_double: false,
            beaver: false,
            max_cube_value: 0,
        };
        let mut results = Vec::new();
        let mut models = vec![
            "stage12",
            "stage12-check",
            "stage12-snake-v2",
            "stage12-snake-v2-check",
        ];
        if std::env::var_os("NEONDOJO_SNAKE_V3_WEIGHTS").is_some() {
            models.extend(["stage12-snake-v3", "stage12-snake-v3-check"]);
        }
        if std::env::var_os("NEONDOJO_SNAKE_V4_WEIGHTS").is_some() {
            models.extend(["stage12-snake-v4", "stage12-snake-v4-check"]);
        }
        if std::env::var_os("NEONDOJO_SNAKE_V5_WEIGHTS").is_some() {
            models.extend(["stage12-snake-v5", "stage12-snake-v5-check"]);
        }
        for model in models {
            let profile = NeonGammonSnapshot::for_model(2, 4, Some(model)).unwrap();
            let (mut runtime, _) = Runtime::initialize(&profile).unwrap();
            let mut run = |req| {
                runtime
                    .dispatch(&req, &|_, _| {}, &std::sync::atomic::AtomicBool::new(false))
                    .unwrap()
                    .0
            };
            let Response::OpponentCube(bot) = run(Request::OpponentCube(OpponentCubeRequest {
                board,
                context: context.clone(),
                difficulty: NeonGammonDifficulty::FullStrength,
                seed: 42,
            })) else {
                panic!()
            };
            let mut cube = |scope, pending_double| {
                run(Request::Cube(CubeRequest {
                    board,
                    scope,
                    context: context::Context {
                        pending_double,
                        ..context.clone()
                    },
                }))
            };
            let Response::CubeDecision(play) = cube(CubeScope::Decision, false) else {
                panic!()
            };
            let Response::CubeDecision(response) = cube(CubeScope::Decision, true) else {
                panic!()
            };
            let Response::CubeEvaluation(analysis) = cube(CubeScope::Evaluation, false) else {
                panic!()
            };
            assert_eq!(play.take.min(play.pass) > play.no_double, bot.should_double);
            assert_eq!(analysis.no_double, response.no_double);
            assert_eq!(analysis.take, response.take);
            results.push((bot.should_double, bot.should_take, analysis.no_double));
        }
        assert!(results[0].0 && !results[1].0);
        for pair in results.as_chunks::<2>().0 {
            assert_eq!(pair[0].1, pair[1].1);
            assert_eq!(pair[0].2, pair[1].2);
        }
    }

    #[test]
    fn known_fork_names_the_reproduced_release() {
        assert_eq!(super::super::native::pinned_fingerprint(), PINNED);
        let pinned = snapshot(PINNED);
        assert!(pinned.has_verified_release_fingerprint());
        assert!(pinned.supports_rollouts());
        let fork = pinned
            .known_fork()
            .expect("the pinned release is recognized");
        assert_eq!(fork.repository, "HendrikReh/neongammon");
        let manifest = include_str!("../../../tools/neongammon/wheel-macos-arm64.sha256");
        assert!(manifest.contains(&format!(
            "v{} (tag commit {})",
            pinned.package_version, fork.revision
        )));
        // Other assets, or the pinned assets under another version, are not.
        let changed = snapshot(&"a".repeat(64));
        assert!(!changed.has_verified_release_fingerprint());
        assert!(!changed.supports_rollouts());
        assert!(changed.known_fork().is_none());
        let relabelled = NeonGammonSnapshot {
            package_version: "4.0.0".into(),
            ..pinned
        };
        assert!(!relabelled.has_verified_release_fingerprint());
        assert!(relabelled.known_fork().is_none());
    }

    #[test]
    fn engine_surfaces_unverified_fingerprints_in_saved_version() {
        let verified = NeonGammonEngine::new(snapshot(PINNED)).unwrap();
        assert!(verified.has_verified_release_fingerprint());
        assert!(
            !verified
                .saved_version()
                .unwrap()
                .contains("unverified fingerprint")
        );

        let unverified = NeonGammonEngine::new(snapshot(&"a".repeat(64))).unwrap();
        assert!(!unverified.has_verified_release_fingerprint());
        assert!(
            unverified
                .saved_version()
                .unwrap()
                .contains("; unverified fingerprint")
        );
        assert!(unverified.snapshot().known_fork().is_none());
    }

    #[test]
    fn engine_accepts_only_the_reproduced_package_version() {
        assert!(NeonGammonEngine::new(snapshot(PINNED)).is_ok());
        for version in ["4.0.1", "3.2.2", "2.0.20261118"] {
            let snapshot = NeonGammonSnapshot {
                package_version: version.into(),
                ..snapshot(PINNED)
            };
            assert!(NeonGammonEngine::new(snapshot).is_err(), "{version}");
        }
    }

    #[test]
    fn difficulty_accepts_only_its_required_checker_depth() {
        assert!(NeonGammonDifficulty::FullStrength.accepts_checker_plies(3));
        assert!(!NeonGammonDifficulty::FullStrength.accepts_checker_plies(2));
        for preset in [
            NeonGammonDifficulty::Beginner,
            NeonGammonDifficulty::Casual,
            NeonGammonDifficulty::Intermediate,
        ] {
            assert!(preset.accepts_checker_plies(1));
            assert!(!preset.accepts_checker_plies(2));
        }
    }

    #[test]
    fn cube_decision_needs_finite_equities_but_no_probabilities() {
        let decision: NeonGammonCubeDecision =
            serde_json::from_value(serde_json::json!({"no_double":0.2,"take":0.3,"pass":1.0}))
                .unwrap();
        decision.validate().unwrap();
        let invalid = NeonGammonCubeDecision {
            take: f64::NAN,
            ..decision
        };
        assert!(invalid.validate().is_err());
        assert!(
            serde_json::from_value::<NeonGammonCubeDecision>(
                serde_json::json!({"no_double":0.2,"take":0.3})
            )
            .is_err()
        );
    }
}
