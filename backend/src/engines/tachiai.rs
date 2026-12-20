//! TachiAI: the native port of BGBlitz's evaluator (`neondojo-tachiai`),
//! run in process on the weights of a local BGBlitz install.
//!
//! Analysis (checker plays, cube decisions and whole games) and bot play:
//! the checker play BGBlitz's bot chooses, its cube actions and whether it
//! accepts a resignation. NeonDojo handles the game rules. A saved
//! [`TachiSnapshot`] pins the install, weight set and a SHA-256 of the files
//! the evaluator reads; a job whose files changed fails instead of
//! evaluating with other weights.
use super::replay::{PreparedGame, PreparedMatch};
use super::{PairedRolloutLine, PairedRolloutLines};
use crate::backgammon::ids::{Field, MatchId};
use crate::engine::{Analysis, Candidate, CubeEquities};
use crate::match_analysis::{
    AnalyzedGame, decision, evaluated_cube_decision, requires_cube_analysis, unavailable_decision,
};
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use neondojo_tachiai::{
    Board, CubeState, DEFAULT_WEIGHT_SET, Equity, Evaluator, MatchContext, Met, RankedPlay,
    Rollout, RolloutControl, RolloutPosition, RolloutSettings, RolloutStat, Scoring, Side,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Overrides where the BGBlitz install is found.
pub(crate) const HOME_ENV: &str = "NEONDOJO_BGBLITZ_HOME";

/// The BGBlitz install TachiAI reads its weights from.
pub(crate) fn bgblitz_home() -> PathBuf {
    std::env::var_os(HOME_ENV)
        .filter(|home| !home.is_empty())
        .map_or_else(
            || PathBuf::from(neondojo_tachiai::DEFAULT_BGBLITZ_HOME),
            PathBuf::from,
        )
}

/// A verified TachiAI installation, saved with every job that uses it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TachiSnapshot {
    /// The BGBlitz install the weights are read from.
    pub bgblitz_home: String,
    /// BGBlitz's version (its app bundle), when it reports one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bgblitz_version: Option<String>,
    pub weight_set: String,
    /// SHA-256 over the weight and bearoff database files, in the order
    /// `neondojo_tachiai::data_files` lists them.
    pub weights_fingerprint: String,
    /// Version of NeonDojo's port.
    pub port_version: String,
    pub threads: u32,
    /// Checker plays valued without the cube (games without a cube).
    #[serde(default)]
    pub cubeless: bool,
    /// The cube search is a property of the job, never of the cached weights.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub enhanced: bool,
}

impl TachiSnapshot {
    /// Reads the install at [`bgblitz_home`], loads it and evaluates a real
    /// position with it.
    pub(crate) async fn probe(threads: u32) -> Result<Self> {
        let home = bgblitz_home();
        tokio::task::spawn_blocking(move || {
            let snapshot = Self {
                bgblitz_version: bgblitz_version(&home),
                weights_fingerprint: fingerprint(&home, DEFAULT_WEIGHT_SET)?,
                bgblitz_home: home.to_string_lossy().into_owned(),
                weight_set: DEFAULT_WEIGHT_SET.into(),
                port_version: neondojo_tachiai::VERSION.into(),
                threads: threads.max(1),
                cubeless: false,
                enhanced: false,
            };
            check_evaluation(&*load(&snapshot)?)?;
            Ok(snapshot)
        })
        .await?
    }

    /// The install path and engine name a probe would record now, without
    /// loading or hashing the weights: `None` when a file the evaluator
    /// reads is missing. For reads that must stay quick.
    pub(crate) async fn installed(provider: super::EngineId) -> Option<(String, String)> {
        let home = bgblitz_home();
        tokio::task::spawn_blocking(move || {
            neondojo_tachiai::data_files(&home, DEFAULT_WEIGHT_SET)
                .iter()
                .all(|path| path.is_file())
                .then(|| {
                    let snapshot = Self {
                        bgblitz_version: bgblitz_version(&home),
                        weights_fingerprint: String::new(),
                        bgblitz_home: home.to_string_lossy().into_owned(),
                        weight_set: DEFAULT_WEIGHT_SET.into(),
                        port_version: neondojo_tachiai::VERSION.into(),
                        threads: 1,
                        cubeless: false,
                        enhanced: provider == super::EngineId::TachiAiEnhanced,
                    };
                    (snapshot.bgblitz_home.clone(), snapshot.name())
                })
        })
        .await
        .ok()
        .flatten()
    }

    pub(crate) fn provider(&self) -> super::EngineId {
        if self.enhanced {
            super::EngineId::TachiAiEnhanced
        } else {
            super::EngineId::TachiAi
        }
    }

    /// The name analyses record as their engine.
    pub fn name(&self) -> String {
        let name = self.provider().display_name();
        match &self.bgblitz_version {
            Some(version) => format!("{name} (BGBlitz {version}, {})", self.weight_set),
            None => format!("{name} (BGBlitz, {})", self.weight_set),
        }
    }
}

/// `CFBundleShortVersionString` of the BGBlitz app bundle.
fn bgblitz_version(home: &Path) -> Option<String> {
    let plist = std::fs::read_to_string(home.join("Bgblitz.app/Contents/Info.plist")).ok()?;
    let rest = &plist[plist.find("<key>CFBundleShortVersionString</key>")?..];
    let start = rest.find("<string>")? + "<string>".len();
    let end = start + rest[start..].find("</string>")?;
    let version = rest[start..end].trim();
    (!version.is_empty() && version.len() <= 64 && !version.contains(char::is_control))
        .then(|| version.to_owned())
}

fn fingerprint(home: &Path, set: &str) -> Result<String> {
    let mut hash = Sha256::new();
    for path in neondojo_tachiai::data_files(home, set) {
        let bytes = std::fs::read(&path)
            .with_context(|| format!("TachiAI cannot read {}", path.display()))?;
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(&bytes);
    }
    Ok(format!("{:x}", hash.finalize()))
}

type CacheKey = (String, String, String, u32);

/// Loaded evaluators by install, weight set, fingerprint and threads. Each
/// was checked against its fingerprint when it was loaded.
fn cache() -> &'static Mutex<HashMap<CacheKey, Arc<Evaluator>>> {
    static CACHE: OnceLock<Mutex<HashMap<CacheKey, Arc<Evaluator>>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// The evaluator for `snapshot`, loading it when its files still have the
/// saved fingerprint.
fn load(snapshot: &TachiSnapshot) -> Result<Arc<Evaluator>> {
    ensure!(
        snapshot.port_version == neondojo_tachiai::VERSION
            || (!snapshot.enhanced && snapshot.port_version == "0.2.0"),
        "This TachiAI profile was saved by port version {}, not {}",
        snapshot.port_version,
        neondojo_tachiai::VERSION
    );
    let key = (
        snapshot.bgblitz_home.clone(),
        snapshot.weight_set.clone(),
        snapshot.weights_fingerprint.clone(),
        snapshot.threads,
    );
    let mut cache = cache()
        .lock()
        .map_err(|_| anyhow!("TachiAI evaluator cache poisoned"))?;
    if let Some(evaluator) = cache.get(&key) {
        return Ok(Arc::clone(evaluator));
    }
    let home = Path::new(&snapshot.bgblitz_home);
    ensure!(
        fingerprint(home, &snapshot.weight_set)? == snapshot.weights_fingerprint,
        "The BGBlitz weights in {} changed since this TachiAI profile was saved",
        home.display()
    );
    let mut evaluator = Evaluator::load(home, &snapshot.weight_set)
        .map_err(|error| anyhow!("TachiAI cannot load BGBlitz's weights: {error}"))?;
    evaluator.set_threads(snapshot.threads as usize);
    let evaluator = Arc::new(evaluator);
    cache.insert(key, Arc::clone(&evaluator));
    Ok(evaluator)
}

/// A real 1-ply evaluation of the opening position must give a valid,
/// symmetric result.
fn check_evaluation(evaluator: &Evaluator) -> Result<()> {
    let board = Board::from_absolute(&crate::backgammon::initial_board())
        .map_err(|error| anyhow!("{error}"))?;
    let white = evaluator.evaluate(&board, Side::White, Side::White).equity;
    let black = evaluator.evaluate(&board, Side::Black, Side::Black).equity;
    super::validate_evaluation(white.equity, &probabilities(&white))?;
    ensure!(
        white.equity.abs() < 0.5 && white.equity.to_bits() == black.equity.to_bits(),
        "TachiAI's opening evaluation is implausible"
    );
    Ok(())
}

/// Win, win gammon, win backgammon, loss, lose gammon, lose backgammon.
fn probabilities(e: &Equity) -> Vec<f64> {
    vec![
        e.win,
        e.gammon,
        e.backgammon,
        e.lose,
        e.gammon_lost,
        e.backgammon_lost,
    ]
}

fn met() -> Arc<Met> {
    static MET: OnceLock<Arc<Met>> = OnceLock::new();
    Arc::clone(MET.get_or_init(|| Arc::new(Met::default())))
}

/// A position as TachiAI sees it: player 0 is White.
#[derive(Clone)]
struct Turn {
    /// The absolute board (`neondojo-rules`).
    absolute: [i32; 26],
    board: Board,
    player: i32,
    side: Side,
    dice: Option<(i32, i32)>,
    scoring: Scoring,
    can_double: bool,
}

fn side(player: i32) -> Side {
    if player == 0 {
        Side::White
    } else {
        Side::Black
    }
}

impl Turn {
    fn decode(position_id: &str, match_id: &str) -> Result<Self> {
        let absolute: [i32; 26] = crate::backgammon::ids::decode_board(position_id, match_id)?
            .try_into()
            .ok()
            .context("Invalid board length")?;
        Self::at(absolute, match_id)
    }

    /// `absolute` in the context of `match_id`.
    fn at(absolute: [i32; 26], match_id: &str) -> Result<Self> {
        let id = MatchId::decode(match_id).context("Invalid GNUbg Match ID")?;
        ensure!(
            id.get(Field::GAME_STATE) == 1,
            "TachiAI requires an active game"
        );
        ensure!(
            id.get(Field::RESIGNED) == 0,
            "TachiAI cannot evaluate a resignation"
        );
        let player = id.get(Field::ON_ROLL);
        let board =
            Board::from_absolute(&absolute).map_err(|error| anyhow!("Invalid board: {error}"))?;
        let value = 1 << id.get(Field::CUBE_LOG2);
        let owner = match id.get(Field::CUBE_OWNER) {
            3 => None,
            owner @ (0 | 1) => Some(side(owner)),
            _ => bail!("Invalid cube owner"),
        };
        let length = id.get(Field::LENGTH);
        let scoring = if length == 0 {
            Scoring::Money {
                cube: CubeState { value, owner },
                jacoby: id.get(Field::NO_JACOBY) == 0,
            }
        } else {
            let scores = [id.get(Field::SCORE_0), id.get(Field::SCORE_1)];
            ensure!(
                scores.iter().all(|&score| score < length),
                "Match has already ended"
            );
            let (white, black) = (length - scores[0], length - scores[1]);
            // The Crawford game has no doubling, so a turned or owned cube
            // marks the flag as impossible: play post-Crawford, as the
            // NeonGammon and PureTD decoders do.
            let crawford = id.get(Field::CRAWFORD) == 1
                && (white == 1 || black == 1)
                && value == 1
                && owner.is_none();
            Scoring::Match {
                game: MatchContext::new(met(), white, black, value, crawford),
                owner,
            }
        };
        let dice = (id.get(Field::DIE_0), id.get(Field::DIE_1));
        let dice = match dice {
            (0, 0) => None,
            (d1 @ 1..=6, d2 @ 1..=6) => Some((d1, d2)),
            _ => bail!("Invalid Match ID dice"),
        };
        Ok(Self {
            absolute,
            board,
            player,
            side: side(player),
            dice,
            scoring,
            can_double: id.can_double(player),
        })
    }
}

/// `steps` (the mover's numbering) as checker notation, hits marked.
fn notation(absolute: &[i32; 26], player: i32, steps: &[(i32, i32)]) -> String {
    if steps.is_empty() {
        return "Cannot move".into();
    }
    let mut local = crate::backgammon::local_board(absolute, player);
    steps
        .iter()
        .map(|&(from, to)| {
            let (from, to) = (from as usize, to as usize);
            let hit = (1..25).contains(&to) && local[to] == -1;
            local[from] -= 1;
            if to > 0 {
                if hit {
                    local[to] = 0;
                }
                local[to] += 1;
            }
            crate::backgammon::notation::format_step(from, to, hit)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A ranked play as checker notation and the play's absolute board.
struct Scored {
    candidate: Candidate,
    after: [i32; 26],
}

fn scored(turn: &Turn, play: &RankedPlay) -> Scored {
    let text = notation(&turn.absolute, turn.player, &play.play.steps);
    Scored {
        candidate: Candidate {
            rank: 0,
            path: (!play.play.steps.is_empty()).then(|| text.clone()),
            notation: text,
            equity: play.equity,
            probabilities: probabilities(&play.probabilities),
            plies: i32::try_from(play.play.ply).ok(),
        },
        after: play.play.position.to_absolute(),
    }
}

fn ranked(mut scored: Vec<Scored>) -> Vec<Candidate> {
    scored
        .iter_mut()
        .enumerate()
        .for_each(|(i, s)| s.candidate.rank = i as i32 + 1);
    scored.into_iter().map(|s| s.candidate).collect()
}

/// The checker plays for `dice`, best first; a single "Cannot move" entry
/// (the position valued as it stands) when no checker can move.
fn checker_plays(
    evaluator: &Evaluator,
    turn: &Turn,
    dice: (i32, i32),
    plies: u32,
    cubeful: bool,
) -> Result<Vec<Scored>> {
    let plays =
        evaluator.rank_plays(&turn.board, turn.side, dice, plies, &turn.scoring, cubeful)?;
    let plays = if plays.is_empty() {
        vec![evaluator.rank_position(&turn.board, turn.side, plies, &turn.scoring, cubeful)?]
    } else {
        plays
    };
    let scored: Vec<Scored> = plays.iter().map(|play| scored(turn, play)).collect();
    for s in &scored {
        super::validate_evaluation(s.candidate.equity, &s.candidate.probabilities)
            .context("Invalid TachiAI evaluation")?;
    }
    Ok(scored)
}

fn analyze_cube(
    evaluator: &Evaluator,
    turn: &Turn,
    plies: u32,
    enhanced: bool,
) -> Result<neondojo_tachiai::CubeAnalysis> {
    let analyze = if enhanced {
        Evaluator::analyze_cube_enhanced
    } else {
        Evaluator::analyze_cube
    };
    Ok(analyze(
        evaluator,
        &turn.board,
        turn.side,
        plies,
        &turn.scoring,
    )?)
}

/// Cube equities from the view of the player on roll, normalised to the
/// current cube (EMG in match play).
fn cube_equities(
    evaluator: &Evaluator,
    turn: &Turn,
    plies: u32,
    enhanced: bool,
) -> Result<CubeEquities> {
    ensure!(turn.can_double, "The player on roll cannot double");
    let cube = analyze_cube(evaluator, turn, plies, enhanced)?;
    let (Some(no_double), Some(take), Some(pass)) =
        (cube.no_double, cube.double_take, cube.double_pass)
    else {
        bail!("TachiAI computed no cube decision for this position");
    };
    let probabilities: [f64; 6] = probabilities(&cube.evaluation.equity)
        .try_into()
        .expect("six probabilities");
    ensure!(
        [no_double, take, pass].iter().all(|v| v.is_finite()),
        "Invalid TachiAI cube equities"
    );
    super::validate_evaluation(cube.evaluation.equity.equity, &probabilities)
        .context("Invalid TachiAI cube evaluation")?;
    Ok(CubeEquities {
        jacoby_cash: None,
        no_double,
        take,
        pass,
        probabilities: Some(probabilities),
    })
}

/// TachiAI with a saved installation.
#[derive(Clone, Debug)]
pub struct TachiEngine {
    snapshot: TachiSnapshot,
}

impl TachiEngine {
    pub fn new(snapshot: TachiSnapshot) -> Self {
        Self { snapshot }
    }

    pub fn snapshot(&self) -> &TachiSnapshot {
        &self.snapshot
    }

    pub fn version(&self) -> String {
        self.snapshot.name()
    }

    pub fn home(&self) -> &str {
        &self.snapshot.bgblitz_home
    }

    /// The same installation valuing checker plays without the cube.
    pub(crate) fn for_cubeless_checker(mut self) -> Self {
        self.snapshot.cubeless = true;
        self
    }

    /// A depth TachiAI plays at, in bot play or engine duels.
    pub(crate) fn check_play_depth(plies: i32) -> Result<u32> {
        let engine = super::EngineId::TachiAi;
        ensure!(
            engine.depths("play").contains(&plies) || engine.depths("duel").contains(&plies),
            "TachiAI does not play at {plies}-ply"
        );
        Ok(plies as u32)
    }

    pub(crate) fn check_depth(plies: i32) -> Result<u32> {
        ensure!(
            super::EngineId::TachiAi.depths("analysis").contains(&plies),
            "TachiAI does not analyse at {plies}-ply"
        );
        Ok(plies as u32)
    }

    /// Runs `work` on the blocking pool with the evaluator, loading it first.
    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Evaluator) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let snapshot = self.snapshot.clone();
        tokio::task::spawn_blocking(move || work(&*load(&snapshot)?))
            .await
            .context("TachiAI evaluation stopped")?
    }

    /// The installation check: the saved files load and evaluate a real
    /// position.
    pub async fn verify(&self) -> Result<String> {
        self.run(check_evaluation).await?;
        Ok(self.version())
    }

    pub async fn analyze(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
        dice: Option<[i32; 2]>,
    ) -> Result<Analysis> {
        let depth = Self::check_depth(plies)?;
        let turn = Turn::decode(position_id, match_id)?;
        let dice = dice
            .map(|[d1, d2]| (d1, d2))
            .or(turn.dice)
            .context("TachiAI needs the dice to analyse checker plays")?;
        ensure!(
            (1..=6).contains(&dice.0) && (1..=6).contains(&dice.1),
            "Invalid dice"
        );
        let cubeful = !self.snapshot.cubeless;
        let scored = self
            .run(move |evaluator| checker_plays(evaluator, &turn, dice, depth, cubeful))
            .await?;
        Ok(self.analysis(plies, scored))
    }

    fn analysis(&self, plies: i32, scored: Vec<Scored>) -> Analysis {
        Analysis {
            engine: self.version(),
            plies,
            cube_enabled: Some(!self.snapshot.cubeless),
            candidates: ranked(scored),
        }
    }

    /// One analysis per roll, in the given order, reporting the number of
    /// evaluated rolls after each.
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
        Self::check_depth(plies)?;
        let mut analyses = Vec::with_capacity(rolls.len());
        for &dice in rolls {
            analyses.push(
                self.analyze(position_id, match_id, plies, Some(dice))
                    .await?,
            );
            evaluated(analyses.len()).await?;
        }
        Ok(analyses)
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
            "Expected a forced pass but TachiAI returned playable moves"
        );
        Ok(result)
    }

    /// Cube equities from the doubler's view, with the engine name and depth.
    pub(crate) async fn cube_equities(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
    ) -> Result<(String, i32, CubeEquities)> {
        let depth = Self::check_depth(plies)?;
        ensure!(
            !self.snapshot.cubeless,
            "A cubeless TachiAI profile has no cube decisions"
        );
        let turn = Turn::decode(position_id, match_id)?;
        let enhanced = self.snapshot.enhanced;
        let equities = self
            .run(move |evaluator| cube_equities(evaluator, &turn, depth, enhanced))
            .await?;
        Ok((self.version(), plies, equities))
    }

    pub async fn analyze_game(&self, sgf: &str, game_no: i32, plies: i32) -> Result<AnalyzedGame> {
        self.analyze_game_with_limit(sgf, game_no, plies, Some(super::GAME_TIMEOUT))
            .await
    }

    pub async fn analyze_game_with_limit(
        &self,
        sgf: &str,
        game_no: i32,
        plies: i32,
        limit: Option<Duration>,
    ) -> Result<AnalyzedGame> {
        let source = sgf.to_owned();
        let replay = tokio::task::spawn_blocking(move || PreparedMatch::parse(&source)).await??;
        self.analyze_prepared_game(&replay, game_no, plies, limit)
            .await
    }

    /// One game of a prepared match. A time limit stops the analysis after
    /// the decision in progress.
    pub(crate) async fn analyze_prepared_game(
        &self,
        replay: &PreparedMatch,
        game_no: i32,
        plies: i32,
        limit: Option<Duration>,
    ) -> Result<AnalyzedGame> {
        let depth = Self::check_depth(plies)?;
        let game = replay.game(game_no)?;
        let cube_enabled = game.cube_rule.native_cube_enabled()?;
        ensure!(
            !(cube_enabled && self.snapshot.cubeless),
            "Cubeless profile cannot analyze a cube-enabled game"
        );
        let work = self.game(game, depth, cube_enabled);
        match limit {
            Some(limit) => tokio::time::timeout(limit, work)
                .await
                .context("TachiAI game analysis timed out")?,
            None => work.await,
        }
    }

    async fn game(
        &self,
        game: &PreparedGame,
        depth: u32,
        cube_enabled: bool,
    ) -> Result<AnalyzedGame> {
        let mut decisions = Vec::new();
        let mut checkers = 0;
        for event in &game.events {
            if event.kind == "resign" {
                continue;
            }
            let checker = event.kind == "checker";
            let needs_cube = if checker {
                requires_cube_analysis(game.position(event)?)?
            } else {
                ensure!(cube_enabled, "Unexpected cube action in cubeless game");
                true
            };
            if needs_cube {
                let turn = Turn::decode(&event.position_id, &event.match_id)?;
                let played = if checker {
                    "no double".into()
                } else {
                    event.notation.to_ascii_lowercase()
                };
                if !checker && !turn.can_double {
                    // A recorded double with a dead cube: importers keep it,
                    // and BGBlitz's cube model has no decision for it. The
                    // double and its answer stay unevaluated and the game
                    // partial. Importers reject every other double `can_double`
                    // refuses (the Crawford game, the opponent's cube).
                    decisions.push(unavailable_decision(event.player, "cube", &played));
                    continue;
                }
                let enhanced = self.snapshot.enhanced;
                let cube = self
                    .run(move |evaluator| cube_equities(evaluator, &turn, depth, enhanced))
                    .await?;
                let response = matches!(played.as_str(), "take" | "drop");
                let sign = if response { -1.0 } else { 1.0 };
                let mut result = evaluated_cube_decision(
                    event.player,
                    &played,
                    sign * cube.no_double,
                    sign * cube.take,
                    sign * cube.pass,
                )?;
                if let Some(evaluation) = &mut result.cube_evaluation {
                    evaluation.probabilities = if response {
                        cube.probabilities.map(crate::engine::flip_probabilities)
                    } else {
                        cube.probabilities
                    };
                }
                if checker {
                    result.checker_no = event.checker_ply;
                }
                decisions.push(result);
            }
            if checker {
                checkers += 1;
                decisions.push(self.checker_decision(event, depth, cube_enabled).await?);
            }
        }
        ensure!(
            checkers == game.positions.len(),
            "Incomplete TachiAI game coverage"
        );
        game.analyzed(self.version(), decisions)
    }

    async fn checker_decision(
        &self,
        event: &crate::import::sgf::SourceMove,
        depth: u32,
        cubeful: bool,
    ) -> Result<crate::match_analysis::Decision> {
        let after: [i32; 26] = event
            .after_board
            .as_slice()
            .try_into()
            .context("Invalid played board")?;
        let mut turn = Turn::decode(&event.position_id, &event.match_id)?;
        let [d1, d2] = event.dice;
        turn.dice = Some((d1, d2));
        let (candidates, played_index) = self
            .run(move |evaluator| with_played(evaluator, &turn, depth, cubeful, after))
            .await?;
        let forced = event.board == event.after_board;
        let best = &candidates[0];
        let played = &candidates[played_index];
        let mut result = decision(
            event.player,
            "checker",
            &event.notation,
            &best.notation,
            (!forced).then_some((played.equity, best.equity)),
        );
        result.checker_no = event.checker_ply;
        result.dice = Some(event.dice);
        if !forced {
            result.checker_candidates = candidates;
        }
        Ok(result)
    }

    /// The checker plays for the dice in the Match ID, best first, with the
    /// play that leads to `after` among them, and its index (practice).
    pub(crate) async fn analyze_played(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
        after: [i32; 26],
    ) -> Result<(Analysis, usize)> {
        let depth = Self::check_depth(plies)?;
        let turn = Turn::decode(position_id, match_id)?;
        ensure!(
            turn.dice.is_some(),
            "TachiAI needs the dice to analyse checker plays"
        );
        let cubeful = !self.snapshot.cubeless;
        let (candidates, played) = self
            .run(move |evaluator| with_played(evaluator, &turn, depth, cubeful, after))
            .await?;
        Ok((
            Analysis {
                engine: self.version(),
                plies,
                cube_enabled: Some(cubeful),
                candidates,
            },
            played,
        ))
    }

    /// Every legal play for the dice in the Match ID, for play feedback,
    /// which grades every legal move. The plays the search keeps at `plies`
    /// carry the search's values, as in an analysis. A play the search
    /// drops is valued alone at [`FEEDBACK_DROPPED_PLIES`] at most and never
    /// above the weakest kept play: valuing each of them at the full depth
    /// takes tens of seconds for a doubles roll at 4-ply. A forced pass
    /// gives the position as it stands.
    pub(crate) async fn legal_plays(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
    ) -> Result<Vec<LegalPlay>> {
        let depth = Self::check_depth(plies)?;
        let turn = Turn::decode(position_id, match_id)?;
        let (d1, d2) = turn
            .dice
            .context("TachiAI needs the dice to analyse checker plays")?;
        let cubeful = !self.snapshot.cubeless;
        self.run(move |evaluator| {
            let mut boards: Vec<[i32; 26]> =
                crate::backgammon::checker_paths(&turn.absolute, turn.player, [d1, d2])?
                    .into_iter()
                    .map(|path| path.board)
                    .collect();
            boards.sort_unstable();
            boards.dedup();
            let kept = checker_plays(evaluator, &turn, (d1, d2), depth, cubeful)?;
            let weakest = kept
                .iter()
                .map(|play| play.candidate.equity)
                .fold(f64::INFINITY, f64::min);
            let mut plays: Vec<LegalPlay> = kept
                .into_iter()
                .map(|play| LegalPlay {
                    after: play.after,
                    equity: play.candidate.equity,
                    probabilities: play.candidate.probabilities,
                })
                .collect();
            let dropped_depth = depth.min(FEEDBACK_DROPPED_PLIES);
            for after in boards {
                if plays.iter().any(|play| play.after == after) {
                    continue;
                }
                let board = Board::from_absolute(&after)
                    .map_err(|error| anyhow!("Invalid legal board: {error}"))?;
                let play = evaluator.rank_position(
                    &board,
                    turn.side,
                    dropped_depth,
                    &turn.scoring,
                    cubeful,
                )?;
                let probabilities = probabilities(&play.probabilities);
                super::validate_evaluation(play.equity, &probabilities)
                    .context("Invalid TachiAI evaluation")?;
                plays.push(LegalPlay {
                    after,
                    equity: play.equity.min(weakest),
                    probabilities,
                });
            }
            Ok(plays)
        })
        .await
    }
}

/// A rollout job, rolled out as BGBlitz rolls out.
#[derive(Debug, Clone)]
pub(crate) struct TachiRollout {
    /// The Match ID of the decision. Its side on roll decides: the mover
    /// of the checker plays, the doubler (before the roll) of a cube
    /// decision.
    pub match_id: String,
    /// The absolute board before the decision.
    pub before: [i32; 26],
    /// The absolute boards after the checker plays to roll out, all on the
    /// same dice; none rolls out the cube decision.
    pub after: Vec<[i32; 26]>,
    pub plies: i32,
    pub trials: u32,
    /// Half-moves after which a trial is cut off and evaluated.
    pub truncation: Option<u32>,
    /// BGBlitz's rollout seed, not 0.
    pub seed: i32,
    /// Trials are played with the doubling cube.
    pub cubeful: bool,
    /// Each roll's luck is taken out of the result. BGBlitz has this for
    /// cubeless rollouts only.
    pub variance_reduction: bool,
}

/// Stops the trials when the job that waits for them goes away.
struct StopRollout(Arc<RolloutControl>);

impl Drop for StopRollout {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl TachiEngine {
    /// Rolls out the plays or the cube decision and reports the trials
    /// played so far, over all lines, to `progress`; an error from
    /// `progress` stops the rollout.
    pub(crate) async fn rollout<F, Fut>(
        &self,
        request: TachiRollout,
        mut progress: F,
    ) -> Result<PairedRolloutLines>
    where
        F: FnMut(u32) -> Fut,
        Fut: std::future::Future<Output = Result<()>>,
    {
        let turn = Turn::at(request.before, &request.match_id)?;
        ensure!(
            turn.dice.is_some() != request.after.is_empty(),
            "A TachiAI rollout needs the dice for checker plays and none for a cube decision"
        );
        let after: Vec<Board> = request
            .after
            .iter()
            .map(Board::from_absolute)
            .collect::<std::result::Result<_, _>>()
            .map_err(|error| anyhow!("Invalid board: {error}"))?;
        ensure!(
            after
                .iter()
                .enumerate()
                .all(|(i, board)| !after[..i].contains(board)),
            "A TachiAI rollout compares different plays"
        );
        let position = RolloutPosition::new(turn.board, turn.side, &turn.scoring);
        let settings = RolloutSettings {
            trials: request.trials,
            ply: u32::try_from(request.plies).context("Invalid rollout depth")?,
            seed: request.seed,
            truncation: request.truncation,
            variance_reduction: request.variance_reduction,
            cubeful: request.cubeful,
        };
        let control = Arc::new(RolloutControl::default());
        let _stop = StopRollout(Arc::clone(&control));
        let trials = request.trials;
        let total = trials.saturating_mul(u32::try_from(after.len().max(1))?);
        let work = self.run({
            let control = Arc::clone(&control);
            move |evaluator| rolled_out(evaluator, &position, &after, &settings, &control)
        });
        tokio::pin!(work);
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        loop {
            tokio::select! {
                lines = &mut work => return lines,
                _ = tick.tick() => {
                    let done = u32::try_from(control.trials_done()).unwrap_or(total);
                    progress(done.min(total)).await?;
                }
            }
        }
    }
}

fn rolled_out(
    evaluator: &Evaluator,
    position: &RolloutPosition,
    after: &[Board],
    settings: &RolloutSettings,
    control: &RolloutControl,
) -> Result<PairedRolloutLines> {
    let line = |stat: &RolloutStat, cubeless: &RolloutStat| {
        let (equity, standard_error) = position.shown(stat);
        PairedRolloutLine {
            equity,
            standard_error,
            probabilities: probabilities(&cubeless.equity),
        }
    };
    let (lines, gap_error) = if after.is_empty() {
        let rollout = evaluator.rollout_position(position, settings, control)?;
        ensure!(
            rollout.trials == settings.trials,
            "The TachiAI rollout was stopped"
        );
        let cube = rollout
            .cube
            .context("TachiAI rolls out no cube decision here")?;
        (
            vec![
                line(&cube.no_double, &rollout.cubeless),
                line(&cube.double_take, &cube.double_take_cubeless),
            ],
            None,
        )
    } else {
        // Best first: back into the order asked for.
        let rollouts = evaluator.rollout_plays(position, after, settings, control)?;
        let rollouts: Vec<&Rollout> = after
            .iter()
            .map(|board| {
                rollouts
                    .iter()
                    .find(|rollout| rollout.position == *board)
                    .context("TachiAI did not roll out a play")
            })
            .collect::<Result<_>>()?;
        ensure!(
            rollouts.iter().all(|r| r.trials == settings.trials),
            "The TachiAI rollout was stopped"
        );
        let gap_error = match rollouts.as_slice() {
            [a, b, ..] => position.shown_gap_error(a, b),
            _ => None,
        };
        (
            rollouts
                .iter()
                .map(|r| line(r.cubeful.as_ref().unwrap_or(&r.cubeless), &r.cubeless))
                .collect(),
            gap_error,
        )
    };
    ensure!(
        lines.iter().all(|line| {
            line.equity.is_finite()
                && line.standard_error.is_finite()
                && line.probabilities.iter().all(|p| p.is_finite())
        }) && gap_error.is_none_or(f64::is_finite),
        "Invalid TachiAI rollout result"
    );
    Ok(PairedRolloutLines {
        trials: settings.trials,
        lines,
        gap_error,
    })
}

impl TachiEngine {
    /// The board after the checker play BGBlitz's bot makes with the dice
    /// in the Match ID (`chooseMove` at `plies`: cubeless equity in money
    /// play, match equity in match play); `None` when no checker can move.
    pub(crate) async fn choose_checker(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
    ) -> Result<Option<[i32; 26]>> {
        let depth = Self::check_play_depth(plies)?;
        let turn = Turn::decode(position_id, match_id)?;
        let dice = turn.dice.context("TachiAI needs the dice to play")?;
        self.run(move |evaluator| {
            let game = match &turn.scoring {
                Scoring::Money { .. } => None,
                Scoring::Match { game, .. } => Some(game),
            };
            let plays =
                evaluator.choose_move(&turn.board, turn.side, turn.side, dice, depth, 1, game);
            Ok(plays.first().map(|play| play.position.to_absolute()))
        })
        .await
    }

    /// BGBlitz's cube decision before the roll of the player on roll: the
    /// doubler, also while a double awaits the answer. Whether it doubles
    /// (a double or redouble, not "too good"), and whether the opponent
    /// takes.
    pub(crate) async fn choose_cube(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
    ) -> Result<CubeChoice> {
        let depth = Self::check_play_depth(plies)?;
        ensure!(
            !self.snapshot.cubeless,
            "A cubeless TachiAI profile has no cube decisions"
        );
        let turn = Turn::decode(position_id, match_id)?;
        ensure!(turn.can_double, "The player on roll cannot double");
        let enhanced = self.snapshot.enhanced;
        self.run(move |evaluator| {
            let cube = analyze_cube(evaluator, &turn, depth, enhanced)?;
            ensure!(
                cube.no_double.is_some(),
                "TachiAI computed no cube decision for this position"
            );
            Ok(CubeChoice {
                double: cube.decision.is_double(),
                take: cube.decision.response == neondojo_tachiai::CubeResponse::Take,
            })
        })
        .await
    }

    /// Whether the bot, `resigner`'s opponent, accepts a resignation of
    /// `level` (1 single, 2 gammon, 3 backgammon): when the points it is
    /// offered are worth at least the cubeful equity of playing on at
    /// `plies`, the best play's when the dice are rolled.
    pub(crate) async fn accepts_resignation(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
        resigner: i32,
        level: i32,
    ) -> Result<bool> {
        let depth = Self::check_play_depth(plies)?;
        ensure!((1..=3).contains(&level), "Invalid resignation level");
        ensure!(matches!(resigner, 0 | 1), "Invalid resigning player");
        let id = MatchId::decode(match_id).context("Invalid GNUbg Match ID")?;
        ensure!(
            id.get(Field::DOUBLED) == 0,
            "Cannot resign with cube response pending"
        );
        let turn = Turn::decode(position_id, match_id)?;
        let cubeful = !self.snapshot.cubeless;
        let enhanced = self.snapshot.enhanced;
        self.run(move |evaluator| {
            let playing_on = match turn.dice {
                Some(dice) => {
                    checker_plays(evaluator, &turn, dice, depth, cubeful)?[0]
                        .candidate
                        .equity
                }
                None => {
                    let cube = analyze_cube(evaluator, &turn, depth, enhanced)?;
                    match &turn.scoring {
                        Scoring::Money { .. } => cube.decision.cubeful,
                        Scoring::Match { game, .. } => {
                            game.emg(turn.side).to_money(cube.decision.cubeful)
                        }
                    }
                }
            };
            let resigned = resignation_value(&turn, side(resigner), level);
            Ok(if turn.player == resigner {
                resigned <= playing_on
            } else {
                resigned >= playing_on
            })
        })
        .await
    }
}

/// What a resignation of `level` by `resigner` is worth to the player on
/// roll, in [`Candidate::equity`]'s units: per cube in money play (a
/// centred cube under the Jacoby rule counts it single), EMG in match play.
fn resignation_value(turn: &Turn, resigner: Side, level: i32) -> f64 {
    let sign = if turn.side == resigner { -1.0 } else { 1.0 };
    match &turn.scoring {
        Scoring::Money { cube, jacoby } => {
            let points = if *jacoby && cube.owner.is_none() {
                1
            } else {
                level
            };
            sign * f64::from(points)
        }
        Scoring::Match { game, .. } => {
            let won = Equity {
                win: 1.0,
                gammon: if level >= 2 { 1.0 } else { 0.0 },
                backgammon: if level >= 3 { 1.0 } else { 0.0 },
                lose: 0.0,
                gammon_lost: 0.0,
                backgammon_lost: 0.0,
                equity: f64::from(level),
            };
            let winner = resigner.opponent();
            let mwc = game.match_equity(&won, winner);
            let mwc = if turn.side == winner { mwc } else { 1.0 - mwc };
            game.emg(turn.side).to_money(mwc)
        }
    }
}

/// The bot's cube actions in a position: whether the player on roll doubles
/// and whether the opponent takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CubeChoice {
    pub double: bool,
    pub take: bool,
}

/// The deepest valuation of a legal play the search dropped, in play
/// feedback.
const FEEDBACK_DROPPED_PLIES: u32 = 2;

/// A legal play's position and value, for play feedback.
pub(crate) struct LegalPlay {
    pub after: [i32; 26],
    pub equity: f64,
    pub probabilities: Vec<f64>,
}

/// The board `after` valued alone at `ply`, with the notation of a legal
/// path to it when there is one.
fn value_position(
    evaluator: &Evaluator,
    turn: &Turn,
    ply: u32,
    cubeful: bool,
    after: [i32; 26],
) -> Result<Scored> {
    let board =
        Board::from_absolute(&after).map_err(|error| anyhow!("Invalid played board: {error}"))?;
    let play = evaluator.rank_position(&board, turn.side, ply, &turn.scoring, cubeful)?;
    let notation = if after == turn.absolute {
        "Cannot move".into()
    } else {
        path_notation(turn, after).context("The played board is not a legal play")?
    };
    let scored = Scored {
        candidate: Candidate {
            rank: 0,
            notation,
            path: None,
            equity: play.equity,
            probabilities: probabilities(&play.probabilities),
            plies: i32::try_from(play.play.ply).ok(),
        },
        after,
    };
    super::validate_evaluation(scored.candidate.equity, &scored.candidate.probabilities)
        .context("Invalid TachiAI evaluation")?;
    Ok(scored)
}

/// Notation of a legal path from the turn's board to `after`.
fn path_notation(turn: &Turn, after: [i32; 26]) -> Option<String> {
    let (d1, d2) = turn.dice?;
    let path = crate::backgammon::checker_paths(&turn.absolute, turn.player, [d1, d2])
        .ok()?
        .into_iter()
        .find(|path| path.board == after)?;
    let steps: Vec<(i32, i32)> = path
        .steps
        .iter()
        .map(|&(from, to, _)| (from as i32, to as i32))
        .collect();
    Some(notation(&turn.absolute, turn.player, &steps))
}

/// The ranked plays with the one leading to `after` among them (valued
/// alone at the depth the others reached when the search left it out),
/// and its index. On an exact tie the played move ranks first, so that
/// `best` and the first candidate agree with the player's move.
fn with_played(
    evaluator: &Evaluator,
    turn: &Turn,
    depth: u32,
    cubeful: bool,
    after: [i32; 26],
) -> Result<(Vec<Candidate>, usize)> {
    let dice = turn.dice.context("Missing dice")?;
    let mut scored = checker_plays(evaluator, turn, dice, depth, cubeful)?;
    if !scored.iter().any(|s| s.after == after) {
        let ply = scored[0].candidate.plies.map_or(depth, |p| p as u32);
        let played = value_position(evaluator, turn, ply, cubeful, after)?;
        let index = scored
            .iter()
            .position(|s| s.candidate.equity < played.candidate.equity)
            .unwrap_or(scored.len());
        scored.insert(index, played);
    }
    let mut played = scored
        .iter()
        .position(|s| s.after == after)
        .context("TachiAI omitted the played checker move")?;
    if played > 0 && scored[played].candidate.equity == scored[0].candidate.equity {
        scored[..=played].rotate_right(1);
        played = 0;
    }
    Ok((ranked(scored), played))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notation_marks_hits_and_bar_entries() {
        // White on roll, a Black blot on White's 20-point.
        let mut board = crate::backgammon::initial_board();
        board[20] = -1;
        board[19] = -4;
        assert_eq!(notation(&board, 0, &[(24, 20), (13, 11)]), "24/20* 13/11");
        assert_eq!(notation(&board, 0, &[]), "Cannot move");
        let mut entering = board;
        entering[25] = 1;
        entering[24] = 1;
        assert_eq!(notation(&entering, 0, &[(25, 20)]), "bar/20*");
    }

    #[test]
    fn decodes_money_and_match_contexts() {
        let mid = crate::backgammon::ids::match_id(0, [0, 0], 1, 3, false, true, 0, [0, 0]);
        let money = Turn::decode("4HPwATDgc/ABMA", &mid).unwrap();
        assert_eq!(money.dice, None);
        assert!(matches!(money.scoring, Scoring::Money { jacoby: true, .. }));
        let mid = crate::backgammon::ids::match_id(7, [3, 5], 2, 1, false, false, 1, [3, 1]);
        let turn = Turn::decode("4HPwATDgc/ABMA", &mid).unwrap();
        assert_eq!(turn.side, Side::Black);
        assert_eq!(turn.dice, Some((3, 1)));
        let Scoring::Match { game, owner } = &turn.scoring else {
            panic!("match scoring");
        };
        assert_eq!(game.aways(Side::White), (4, 2));
        assert_eq!(game.cube(), 2);
        assert_eq!(*owner, Some(Side::Black));
    }

    #[test]
    fn normalizes_impossible_crawford_flags_while_preserving_valid_crawford() {
        use neondojo_tachiai::GameState;
        let state = |length, scores, cube_value, cube_owner, player| {
            let mid = crate::backgammon::ids::match_id(
                length,
                scores,
                cube_value,
                cube_owner,
                true,
                false,
                player,
                [3, 1],
            );
            let turn = Turn::decode("4HPwATDgc/ABMA", &mid).unwrap();
            let Scoring::Match { game, .. } = &turn.scoring else {
                panic!("match scoring");
            };
            game.game_state()
        };
        for (length, scores, player) in [
            (7, [6, 4], 0),
            (7, [6, 4], 1),
            (7, [4, 6], 0),
            (7, [4, 6], 1),
        ] {
            assert_eq!(
                state(length, scores, 1, 3, player),
                GameState::Crawford,
                "valid Crawford must be preserved: length={length} scores={scores:?} player={player}"
            );
        }
        for (desc, scores, cube_value, cube_owner) in [
            ("cube value > 1", [6, 4], 2, 3),
            ("cube owned by player 0", [6, 4], 1, 0),
            ("cube owned by player 1", [4, 6], 1, 1),
            ("doubled and owned", [4, 6], 2, 0),
        ] {
            assert_eq!(
                state(7, scores, cube_value, cube_owner, 0),
                GameState::PostCrawford,
                "impossible Crawford flag ({desc}) must be cleared"
            );
        }
        assert_eq!(state(7, [4, 4], 1, 3, 0), GameState::PreCrawford);
    }

    /// TachiAI on the local BGBlitz install, or `None` (skipped) without one.
    async fn installed() -> Option<TachiEngine> {
        match TachiSnapshot::probe(2).await {
            Ok(snapshot) => Some(TachiEngine::new(snapshot)),
            Err(error) => {
                eprintln!("skipped: no BGBlitz install ({error:#})");
                None
            }
        }
    }

    fn opening(player: i32, dice: [i32; 2], length: i32) -> (String, String) {
        let board = crate::backgammon::initial_board();
        let board = if player == 0 {
            board
        } else {
            crate::backgammon::local_board(&board, 1)
        };
        (
            crate::backgammon::ids::position_id(&board, player),
            crate::backgammon::ids::match_id(length, [0, 0], 1, 3, false, false, player, dice),
        )
    }

    #[tokio::test]
    async fn analyzes_the_opening_roll_for_both_players() {
        let Some(engine) = installed().await else {
            return;
        };
        assert!(engine.version().starts_with("TachiAI (BGBlitz"));
        assert_eq!(engine.verify().await.unwrap(), engine.version());
        for (player, length) in [(0, 0), (1, 0), (0, 7)] {
            let (pid, mid) = opening(player, [3, 1], length);
            for plies in [1, 2] {
                let analysis = engine.analyze(&pid, &mid, plies, None).await.unwrap();
                assert_eq!(analysis.plies, plies);
                assert_eq!(analysis.cube_enabled, Some(true));
                let best = &analysis.candidates[0];
                assert_eq!(best.rank, 1);
                let mut steps: Vec<&str> = best.notation.split(' ').collect();
                steps.sort_unstable();
                assert_eq!(steps, ["6/5", "8/5"], "{player} {length} {plies}");
                assert_eq!(best.plies, Some(plies));
                assert!(
                    analysis
                        .candidates
                        .windows(2)
                        .all(|w| w[0].equity >= w[1].equity)
                );
                // Money equity per cube, match equity as EMG: both small at the start.
                assert!(best.equity.abs() < 0.5, "{}", best.equity);
            }
        }
    }

    /// The opening position with `player` to act: the request of a rollout
    /// of `plays` (steps in the player's own numbering), or without one of
    /// the cube decision.
    fn opening_rollout(
        player: i32,
        dice: [i32; 2],
        length: i32,
        plays: &[&[(usize, usize)]],
    ) -> TachiRollout {
        let before = crate::backgammon::initial_board();
        let after = plays
            .iter()
            .map(|play| {
                let mut local = crate::backgammon::local_board(&before, player);
                for &(from, to) in *play {
                    local[from] -= 1;
                    local[to] += 1;
                }
                // `local_board` is its own inverse.
                crate::backgammon::local_board(&local, player)
            })
            .collect();
        TachiRollout {
            match_id: crate::backgammon::ids::match_id(
                length,
                [0, 0],
                1,
                3,
                false,
                false,
                player,
                dice,
            ),
            before,
            after,
            plies: 1,
            trials: 36,
            truncation: Some(6),
            seed: 11,
            cubeful: true,
            variance_reduction: false,
        }
    }

    /// 3-1: making the 5-point, and breaking the 6-point.
    const POINT: &[(usize, usize)] = &[(8, 5), (6, 5)];
    const BROKEN: &[(usize, usize)] = &[(6, 3), (6, 5)];

    #[tokio::test]
    async fn rolls_out_plays_and_cube_decisions_for_the_side_on_roll() {
        let Some(engine) = installed().await else {
            return;
        };
        let idle = |_| async { Ok(()) };
        for length in [0, 7] {
            let mut by_player = Vec::new();
            for player in [0, 1] {
                let request = opening_rollout(player, [3, 1], length, &[BROKEN, POINT]);
                let plays = engine.rollout(request.clone(), idle).await.unwrap();
                assert_eq!((plays.trials, plays.lines.len()), (36, 2));
                for line in &plays.lines {
                    assert!(line.standard_error > 0., "{line:?}");
                    let p = &line.probabilities;
                    assert!((p[0] + p[3] - 1.).abs() < 1e-9, "{p:?}");
                }
                // The mover's view, in the order asked for.
                let (broken, point) = (&plays.lines[0], &plays.lines[1]);
                assert!(point.equity > broken.equity, "{plays:?}");
                assert!(point.probabilities[0] > 0.5, "{plays:?}");
                // The plays share their dice: their difference is known
                // better than two independent rollouts would know it.
                let gap_error = plays.gap_error.unwrap();
                assert!(
                    gap_error > 0. && gap_error < point.standard_error.hypot(broken.standard_error),
                    "{plays:?}"
                );
                // Without the cube BGBlitz takes the luck of the dice out.
                if player == 0 {
                    let plain = TachiRollout {
                        cubeful: false,
                        truncation: Some(2),
                        ..request.clone()
                    };
                    let reduced = TachiRollout {
                        variance_reduction: true,
                        ..plain.clone()
                    };
                    let plain = engine.rollout(plain, idle).await.unwrap();
                    let reduced = engine.rollout(reduced, idle).await.unwrap();
                    assert!(
                        reduced.lines[1].equity > reduced.lines[0].equity,
                        "{reduced:?}"
                    );
                    assert!(
                        reduced
                            .lines
                            .iter()
                            .zip(&plain.lines)
                            .all(|(with, without)| {
                                with.standard_error > 0.
                                    && with.standard_error < without.standard_error
                            }),
                        "{reduced:?} {plain:?}"
                    );
                }
                // Each play alone gets the same line.
                let alone = TachiRollout {
                    after: vec![request.after[1]],
                    ..request
                };
                let alone = engine.rollout(alone, idle).await.unwrap();
                assert_eq!((&alone.lines[0], alone.gap_error), (point, None));

                let cube = engine
                    .rollout(opening_rollout(player, [0, 0], length, &[]), idle)
                    .await
                    .unwrap();
                assert_eq!((cube.trials, cube.lines.len()), (36, 2));
                assert!(
                    cube.lines.iter().all(|line| line.standard_error > 0.),
                    "{cube:?}"
                );
                assert_eq!(cube.gap_error, None);
                // A won race without a gammon: one point at the current
                // cube, two after a take.
                let mut race = [0; 26];
                race[1] = 3;
                race[19] = -14;
                let mut won = opening_rollout(player, [0, 0], length, &[]);
                won.before = crate::backgammon::local_board(&race, player);
                won.truncation = None;
                let won = engine.rollout(won, idle).await.unwrap();
                let (no_double, double_take) = (&won.lines[0], &won.lines[1]);
                // BGBlitz takes a decided game's result from its evaluator,
                // which is a hair off the exact win.
                assert!((no_double.equity - 1.).abs() < 1e-5, "{won:?}");
                if length == 0 {
                    assert!((double_take.equity - 2.).abs() < 1e-5, "{won:?}");
                } else {
                    assert!(double_take.equity > 1.5, "{won:?}");
                }
                for line in &won.lines {
                    assert!(line.standard_error < 1e-5, "{won:?}");
                    assert!((line.probabilities[0] - 1.).abs() < 1e-5, "{won:?}");
                    assert!(line.probabilities[1] < 1e-5, "{won:?}");
                }
                by_player.push((plays, cube));
            }
            // Either colour gets the same result from its own side.
            let close = |a: &PairedRolloutLines, b: &PairedRolloutLines| {
                a.lines.iter().zip(&b.lines).all(|(x, y)| {
                    (x.equity - y.equity).abs() < 1e-9
                        && (x.standard_error - y.standard_error).abs() < 1e-9
                })
            };
            let (white, black) = (&by_player[0], &by_player[1]);
            assert!(close(&white.0, &black.0), "{white:?} {black:?}");
            assert!(close(&white.1, &black.1), "{white:?} {black:?}");
        }
    }

    #[tokio::test]
    async fn a_rollout_reports_progress_and_stops_with_its_job() {
        let Some(engine) = installed().await else {
            return;
        };
        let mut request = opening_rollout(0, [3, 1], 0, &[POINT, BROKEN]);
        request.trials = 360;
        request.truncation = None;
        let seen = std::sync::Mutex::new(Vec::new());
        let lines = engine
            .rollout(request.clone(), |done| {
                seen.lock().unwrap().push(done);
                async { Ok(()) }
            })
            .await
            .unwrap();
        assert_eq!(lines.trials, 360);
        // Trials over both plays.
        let seen = seen.into_inner().unwrap();
        assert!(seen.windows(2).all(|w| w[0] <= w[1]) && seen.iter().all(|&n| n <= 720));
        // A job that loses its lease stops the trials.
        let lost = engine
            .rollout(request.clone(), |_| async {
                anyhow::bail!("Job lease was lost")
            })
            .await;
        assert_eq!(lost.unwrap_err().to_string(), "Job lease was lost");
        // Settings BGBlitz does not roll out, and requests that make no sense.
        for broken in [
            TachiRollout {
                seed: 0,
                ..request.clone()
            },
            TachiRollout {
                variance_reduction: true,
                ..request.clone()
            },
            TachiRollout {
                after: Vec::new(),
                ..request.clone()
            },
            TachiRollout {
                after: vec![request.after[0]; 2],
                ..request.clone()
            },
        ] {
            assert!(engine.rollout(broken, |_| async { Ok(()) }).await.is_err());
        }
    }

    #[tokio::test]
    async fn feedback_values_dropped_plays_at_a_capped_depth() {
        let Some(engine) = installed().await else {
            return;
        };
        let (pid, mid) = opening(0, [2, 2], 0);
        let kept = engine
            .analyze(&pid, &mid, 3, None)
            .await
            .unwrap()
            .candidates;
        let plays = engine.legal_plays(&pid, &mid, 3).await.unwrap();
        let board = crate::backgammon::initial_board();
        let mut legal: Vec<[i32; 26]> = crate::backgammon::checker_paths(&board, 0, [2, 2])
            .unwrap()
            .into_iter()
            .map(|path| path.board)
            .collect();
        legal.sort_unstable();
        legal.dedup();
        let mut valued: Vec<[i32; 26]> = plays.iter().map(|play| play.after).collect();
        valued.sort_unstable();
        assert_eq!(valued, legal, "each legal play once");
        // The kept plays come first with the analysis values.
        assert!(kept.len() < plays.len(), "the search drops plays");
        for (candidate, play) in kept.iter().zip(&plays) {
            assert_eq!(candidate.equity, play.equity);
            assert_eq!(candidate.probabilities, play.probabilities);
        }
        // A dropped play: its own 2-ply value, never above the weakest kept.
        let weakest = kept.last().unwrap().equity;
        let turn = Turn::decode(&pid, &mid).unwrap();
        let cubeful = !engine.snapshot.cubeless;
        let dropped: Vec<(f64, f64)> = engine
            .run({
                let afters: Vec<[i32; 26]> =
                    plays[kept.len()..].iter().map(|play| play.after).collect();
                move |evaluator| {
                    afters
                        .into_iter()
                        .map(|after| {
                            let alone = value_position(evaluator, &turn, 2, cubeful, after)?;
                            Ok(alone.candidate.equity)
                        })
                        .collect::<Result<Vec<f64>>>()
                }
            })
            .await
            .unwrap()
            .into_iter()
            .zip(plays[kept.len()..].iter().map(|play| play.equity))
            .collect();
        for (alone, shown) in dropped {
            assert_eq!(shown, alone.min(weakest));
        }
    }

    #[tokio::test]
    async fn the_played_move_is_valued_when_the_search_drops_it() {
        let Some(engine) = installed().await else {
            return;
        };
        let (pid, mid) = opening(0, [6, 5], 0);
        let board = crate::backgammon::initial_board();
        let played = crate::backgammon::checker_paths(&board, 0, [6, 5])
            .unwrap()
            .into_iter()
            .find(|path| path.steps.iter().all(|&(from, _, _)| from == 13))
            .unwrap();
        let (analysis, index) = engine
            .analyze_played(&pid, &mid, 2, played.board)
            .await
            .unwrap();
        let chosen = &analysis.candidates[index];
        let mut steps: Vec<&str> = chosen.notation.split(' ').collect();
        steps.sort_unstable();
        assert_eq!(steps, ["13/7", "13/8"]);
        assert_eq!(chosen.plies, analysis.candidates[0].plies);
        assert!(chosen.equity < analysis.candidates[0].equity);
        let best = &analysis.candidates[0].notation;
        assert!(best.starts_with("24/") && best.ends_with("/13"), "{best}");
    }

    #[tokio::test]
    async fn enhanced_snapshot_selects_the_same_search_for_analysis_and_play() {
        let Some(original) = installed().await else {
            return;
        };
        let mut board = [0; 26];
        board[6] = 1;
        board[24] = -1;
        let pid = crate::backgammon::ids::position_id(&board, 0);
        let mid = crate::backgammon::ids::match_id(3, [1, 2], 1, 3, false, false, 0, [0, 0]);
        let old = serde_json::to_value(original.snapshot()).unwrap();
        assert!(old.get("enhanced").is_none());
        let mut snapshot: TachiSnapshot = serde_json::from_value(old).unwrap();
        assert!(!snapshot.enhanced);
        snapshot.enhanced = true;
        let bot = TachiEngine::new(
            serde_json::from_value(serde_json::to_value(snapshot).unwrap()).unwrap(),
        );
        let (name, depth, cube) = bot.cube_equities(&pid, &mid, 3).await.unwrap();
        assert!(name.starts_with("TachiAI Enhanced (BGBlitz"));
        assert_eq!(depth, 3);
        assert_eq!((cube.no_double, cube.take, cube.pass), (0.5, 2.0, 1.0));
        assert_eq!(
            bot.choose_cube(&pid, &mid, 3).await.unwrap(),
            CubeChoice {
                double: true,
                take: false
            }
        );
        // An evaluator shared through the weight cache must remain unchanged.
        let (_, _, baseline) = original.cube_equities(&pid, &mid, 3).await.unwrap();
        assert!((baseline.no_double - 0.925).abs() < 1e-10);
    }

    #[tokio::test]
    async fn cube_equities_are_normalised_to_the_cube() {
        let Some(engine) = installed().await else {
            return;
        };
        // White far ahead in a race, a gammon likely: a pass is worth 1 per cube.
        let mut board = [0; 26];
        board[1] = 3;
        board[2] = 3;
        board[3] = 3;
        board[4] = 3;
        board[5] = 3;
        board[13] = -8;
        board[12] = -7;
        let pid = crate::backgammon::ids::position_id(&board, 0);
        for (length, owner) in [(0, 3), (0, 0), (9, 3)] {
            let mid = crate::backgammon::ids::match_id(
                length,
                [0, 0],
                if owner == 3 { 1 } else { 2 },
                owner,
                false,
                false,
                0,
                [0, 0],
            );
            let (name, plies, cube) = engine.cube_equities(&pid, &mid, 2).await.unwrap();
            assert_eq!((name.as_str(), plies), (engine.version().as_str(), 2));
            assert_eq!(cube.pass, 1.0, "{length} {owner}");
            assert!(
                cube.no_double > 0.8 && cube.take > 1.0,
                "{} {}",
                cube.no_double,
                cube.take
            );
            let p = cube.probabilities.unwrap();
            assert!(p[0] > 0.99 && (p[0] + p[3] - 1.0).abs() < 1e-9);
        }
        // Black owns the cube: White cannot double.
        let mid = crate::backgammon::ids::match_id(0, [0, 0], 2, 1, false, false, 0, [0, 0]);
        assert!(engine.cube_equities(&pid, &mid, 1).await.is_err());
    }

    #[tokio::test]
    async fn analyzes_a_whole_game() {
        let Some(engine) = installed().await else {
            return;
        };
        let replay = PreparedMatch::parse(crate::benchmarks::REFERENCE_SGF).unwrap();
        let game = engine
            .analyze_prepared_game(&replay, 1, 1, None)
            .await
            .unwrap();
        assert!(game.cube_enabled);
        assert_eq!(game.engine, engine.version());
        let prepared = replay.game(1).unwrap();
        let checkers: Vec<_> = game
            .decisions
            .iter()
            .filter(|d| d.kind == "checker")
            .collect();
        assert_eq!(checkers.len(), prepared.positions.len());
        assert!(game.decisions.iter().any(|d| d.kind == "cube"));
        for (index, decision) in game.decisions.iter().enumerate() {
            assert_eq!(decision.decision_no, index as i32 + 1);
            if decision.kind == "checker" && decision.evaluation_status == "evaluated" {
                let candidates = &decision.checker_candidates;
                assert_eq!(candidates[0].notation, decision.best);
                assert!(decision.equity_loss >= 0.0);
                assert!(
                    candidates
                        .iter()
                        .any(|c| Some(c.equity) == decision.played_equity)
                );
            }
        }
        assert!(
            engine
                .clone()
                .for_cubeless_checker()
                .analyze_prepared_game(&replay, 1, 1, None)
                .await
                .is_err()
        );
    }

    /// A recorded double with a dead cube (the doubler's score plus the cube
    /// reaches the match length) leaves that cube decision and its answer
    /// unevaluated; every other decision of the game is analysed, the live
    /// double as before. Both colours.
    #[tokio::test]
    async fn a_dead_cube_double_leaves_only_that_cube_action_unevaluated() {
        let Some(engine) = installed().await else {
            return;
        };
        // 3-point match. The trailer doubles legally (0 + 1 < 3), the leader
        // takes and redoubles a dead cube (1 + 2 = 3).
        let games = [
            (
                0,
                "(;GM[6]MI[length:3][ws:1][bs:0];W[31hefe];B[double];W[take];B[42qusu]\
                 ;W[double];B[take];W[31mjfe];B[63agad])",
                [
                    (0, "checker", "evaluated"),
                    (1, "cube", "evaluated"),
                    (0, "cube", "evaluated"),
                    (1, "checker", "evaluated"),
                    (0, "cube", "unavailable"),
                    (1, "cube", "unavailable"),
                    (0, "checker", "evaluated"),
                    (1, "checker", "evaluated"),
                ]
                .as_slice(),
            ),
            (
                1,
                "(;GM[6]MI[length:3][ws:0][bs:1];B[31qtst];W[double];B[take];W[42hdfd]\
                 ;B[double];W[drop])",
                [
                    (1, "checker", "evaluated"),
                    (0, "cube", "evaluated"),
                    (1, "cube", "evaluated"),
                    (0, "checker", "evaluated"),
                    (1, "cube", "unavailable"),
                    (0, "cube", "unavailable"),
                ]
                .as_slice(),
            ),
        ];
        for (leader, sgf, expected) in games {
            let game = engine.analyze_game(sgf, 1, 1).await.unwrap();
            let shape: Vec<_> = game
                .decisions
                .iter()
                .map(|d| (d.player, d.kind.as_str(), d.evaluation_status.as_str()))
                .collect();
            assert_eq!(shape, expected, "leader {leader}");
            let played: Vec<_> = game
                .decisions
                .iter()
                .filter(|d| d.kind == "cube")
                .map(|d| d.played.as_str())
                .collect();
            assert_eq!(played[..2], ["double", "take"], "leader {leader}");
            for (index, decision) in game.decisions.iter().enumerate() {
                assert_eq!(decision.decision_no, index as i32 + 1);
                if decision.evaluation_status == "unavailable" {
                    assert_eq!(decision.player == leader, decision.played == "double");
                    assert_eq!((decision.played_equity, decision.best_equity), (None, None));
                    assert_eq!(decision.equity_loss, 0.0);
                    assert_eq!(decision.severity, "none");
                    assert!(decision.cube_evaluation.is_none());
                    assert!(decision.best.is_empty());
                } else {
                    assert!(
                        crate::match_analysis::evaluated_equities(decision).is_some(),
                        "leader {leader}: {decision:?}"
                    );
                }
            }
            // The legal double is valued exactly as a cube decision alone.
            let prepared = PreparedMatch::parse(sgf).unwrap();
            let offer = prepared
                .game(1)
                .unwrap()
                .events
                .iter()
                .find(|event| event.kind == "cube")
                .unwrap();
            let (_, _, cube) = engine
                .cube_equities(&offer.position_id, &offer.match_id, 1)
                .await
                .unwrap();
            let doubled = &game.decisions[1];
            let evaluation = doubled.cube_evaluation.as_ref().unwrap();
            assert_eq!(
                (
                    evaluation.no_double,
                    evaluation.double_take,
                    evaluation.double_pass
                ),
                (cube.no_double, cube.take, cube.pass),
                "leader {leader}"
            );
            let answer = game.decisions[2].cube_evaluation.as_ref().unwrap();
            assert_eq!(answer.double_take, -cube.take, "leader {leader}");
        }
    }

    /// Position and Match IDs for `absolute` with `player` on roll.
    fn ids(absolute: &[i32; 26], player: i32, length: i32, dice: [i32; 2]) -> (String, String) {
        (
            crate::backgammon::ids::position_id(absolute, player),
            crate::backgammon::ids::match_id(length, [0, 0], 1, 3, false, false, player, dice),
        )
    }

    #[tokio::test]
    async fn the_bot_plays_the_opening_and_passes_when_blocked() {
        let Some(engine) = installed().await else {
            return;
        };
        for player in [0, 1] {
            let start = crate::backgammon::initial_board();
            let (pid, mid) = ids(&start, player, 0, [3, 1]);
            let after = engine.choose_checker(&pid, &mid, 2).await.unwrap().unwrap();
            // 8/5 6/5 in the mover's numbering.
            let expected = crate::backgammon::checker_paths(&start, player, [3, 1])
                .unwrap()
                .into_iter()
                .find(|path| {
                    let mut steps: Vec<_> = path.steps.iter().map(|&(f, t, _)| (f, t)).collect();
                    steps.sort_unstable();
                    steps == [(6, 5), (8, 5)]
                })
                .unwrap()
                .board;
            assert_eq!(after, expected, "player {player}");
        }
        // White on the bar against Black's closed board.
        let mut closed = [0; 26];
        closed[25] = 1;
        closed[1] = 14;
        closed[19..=24].fill(-2);
        closed[18] = -3;
        let (pid, mid) = ids(&closed, 0, 0, [6, 4]);
        assert_eq!(engine.choose_checker(&pid, &mid, 1).await.unwrap(), None);
        assert!(engine.choose_checker(&pid, &mid, 5).await.is_err());
    }

    #[tokio::test]
    async fn the_bot_doubles_and_answers_like_bgblitz() {
        let Some(engine) = installed().await else {
            return;
        };
        // Last roll: White bears off 4 and 1 with 29 of 36 rolls; Black,
        // with 19% to win, must pass.
        let mut last_roll = [0; 26];
        last_roll[4] = 1;
        last_roll[1] = 1;
        last_roll[24] = -1;
        let (pid, mid) = ids(&last_roll, 0, 0, [0, 0]);
        let cube = engine.choose_cube(&pid, &mid, 2).await.unwrap();
        assert_eq!(
            cube,
            CubeChoice {
                double: true,
                take: false
            }
        );
        let start = crate::backgammon::initial_board();
        let (pid, mid) = ids(&start, 1, 7, [0, 0]);
        let cube = engine.choose_cube(&pid, &mid, 2).await.unwrap();
        assert_eq!(
            cube,
            CubeChoice {
                double: false,
                take: true
            }
        );
        let cubeless = engine.clone().for_cubeless_checker();
        assert!(cubeless.choose_cube(&pid, &mid, 2).await.is_err());
    }

    #[tokio::test]
    async fn the_bot_accepts_a_resignation_worth_playing_on() {
        let Some(engine) = installed().await else {
            return;
        };
        // White bears off her last checker next roll; Black, with none
        // off and none home, is gammoned.
        let mut gammon = [0; 26];
        gammon[1] = 1;
        gammon[7..=11].fill(-3);
        // The bot (White) on roll; Black resigns.
        let (pid, mid) = ids(&gammon, 0, 0, [0, 0]);
        let accepts = async |level| {
            engine
                .accepts_resignation(&pid, &mid, 2, 1, level)
                .await
                .unwrap()
        };
        assert!(!accepts(1).await);
        assert!(accepts(2).await);
        assert!(accepts(3).await);
        // Black, the resigner, on roll with the dice.
        let (pid, mid) = ids(&gammon, 1, 0, [6, 5]);
        let accepts = async |level| {
            engine
                .accepts_resignation(&pid, &mid, 2, 1, level)
                .await
                .unwrap()
        };
        assert!(!accepts(1).await);
        assert!(accepts(2).await);
        assert!(
            engine
                .accepts_resignation(&pid, &mid, 2, 1, 4)
                .await
                .is_err()
        );
    }

    #[test]
    fn resignations_are_valued_in_the_analysis_units() {
        let start = crate::backgammon::initial_board();
        let turn = |length, jacoby, owner| {
            let mid = crate::backgammon::ids::match_id(
                length,
                [0, 0],
                if owner == 3 { 1 } else { 2 },
                owner,
                false,
                jacoby,
                0,
                [0, 0],
            );
            Turn::decode(&crate::backgammon::ids::position_id(&start, 0), &mid).unwrap()
        };
        // Money: per cube; the Jacoby rule counts a centred-cube gammon single.
        let money = turn(0, false, 3);
        assert_eq!(resignation_value(&money, Side::Black, 2), 2.0);
        assert_eq!(resignation_value(&money, Side::White, 3), -3.0);
        let jacoby = turn(0, true, 3);
        assert_eq!(resignation_value(&jacoby, Side::Black, 2), 1.0);
        assert_eq!(resignation_value(&turn(0, true, 0), Side::Black, 2), 2.0);
        // Match: EMG, where a single game is worth exactly one.
        let game = turn(5, false, 3);
        let single = resignation_value(&game, Side::Black, 1);
        let gammon = resignation_value(&game, Side::Black, 2);
        assert!((single - 1.0).abs() < 1e-12, "{single}");
        assert!(gammon > single);
        assert!((resignation_value(&game, Side::White, 1) + 1.0).abs() < 1e-12);
    }

    #[test]
    fn depths_follow_the_configuration() {
        assert!(TachiEngine::check_depth(1).is_ok());
        assert!(TachiEngine::check_depth(4).is_ok());
        assert!(TachiEngine::check_depth(5).is_err());
        assert!(TachiEngine::check_depth(0).is_err());
        assert!(TachiEngine::check_play_depth(4).is_ok());
        assert!(TachiEngine::check_play_depth(5).is_err());
    }
}
