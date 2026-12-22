//! TachiAI: the native port of BGBlitz's evaluator (`neondojo-tachiai`),
//! run in process on the weights of a local BGBlitz install.
//!
//! Analysis (checker plays, cube decisions and whole games) and bot play:
//! the checker play BGBlitz's bot chooses, its cube actions and whether it
//! accepts a resignation. NeonDojo handles the game rules. A saved
//! [`TachiSnapshot`] pins the install, weight set and a SHA-256 of the files
//! the evaluator reads; a job whose files changed fails instead of
//! evaluating with other weights.
use super::asset_cache::LoadCache;
use super::in_process::{Backend, Cube, CubeChoice, InProcessEngine, LegalPlay, Scored, Stake};
use super::{PairedRolloutLine, PairedRolloutLines};
use crate::engine::{Candidate, CubeEquities};
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use neondojo_tachiai::{
    Board, CubeState, DEFAULT_WEIGHT_SET, Equity, Evaluator, MatchContext, Met, RankedPlay,
    Rollout, RolloutControl, RolloutPosition, RolloutSettings, RolloutStat, Scoring, Side,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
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
            // The fingerprint was just computed from these files.
            check_evaluation(&*load_with(&snapshot, true)?)?;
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
    super::asset_cache::fingerprint("TachiAI", neondojo_tachiai::data_files(home, set))
}

type CacheKey = (String, String, String, u32);

/// Loaded evaluators by install, weight set, fingerprint and threads. Each
/// was checked against its fingerprint when it was loaded.
static CACHE: LoadCache<CacheKey, Evaluator> = LoadCache::new("TachiAI");

/// The evaluator for `snapshot`, loading it when its files still have the
/// saved fingerprint.
fn load(snapshot: &TachiSnapshot) -> Result<Arc<Evaluator>> {
    load_with(snapshot, false)
}

/// `fingerprint_verified`: the caller computed `snapshot.weights_fingerprint`
/// from these files itself, so a cache miss need not hash them again.
fn load_with(snapshot: &TachiSnapshot, fingerprint_verified: bool) -> Result<Arc<Evaluator>> {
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
    CACHE.get_or_load(key, || {
        let home = Path::new(&snapshot.bgblitz_home);
        ensure!(
            fingerprint_verified
                || fingerprint(home, &snapshot.weight_set)? == snapshot.weights_fingerprint,
            "The BGBlitz weights in {} changed since this TachiAI profile was saved",
            home.display()
        );
        let mut evaluator = Evaluator::load(home, &snapshot.weight_set)
            .map_err(|error| anyhow!("TachiAI cannot load BGBlitz's weights: {error}"))?;
        evaluator.set_threads(snapshot.threads as usize);
        Ok(evaluator)
    })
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

/// A decision as TachiAI sees it: player 0 is White.
pub(crate) struct Position {
    board: Board,
    side: Side,
    scoring: Scoring,
}

type Turn = super::in_process::Turn<TachiSnapshot>;

fn side(player: i32) -> Side {
    if player == 0 {
        Side::White
    } else {
        Side::Black
    }
}

fn scoring(cube: Cube, stake: Stake) -> Scoring {
    let owner = cube.owner.map(side);
    match stake {
        Stake::Money { jacoby } => Scoring::Money {
            cube: CubeState {
                value: cube.value,
                owner,
            },
            jacoby,
        },
        Stake::Match {
            away: [white, black],
            crawford,
        } => Scoring::Match {
            game: MatchContext::new(met(), white, black, cube.value, crawford),
            owner,
        },
    }
}

/// `steps` (the mover's numbering) as checker notation, hits marked.
fn notation(absolute: &[i32; 26], player: i32, steps: &[(i32, i32)]) -> String {
    let steps = steps.iter().map(|&(from, to)| (from as usize, to as usize));
    crate::backgammon::notation::format_play(absolute, player, steps)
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

/// The checker plays for `dice`, best first; a single "Cannot move" entry
/// (the position valued as it stands) when no checker can move.
fn checker_plays(
    evaluator: &Evaluator,
    turn: &Turn,
    dice: (i32, i32),
    plies: u32,
    cubeful: bool,
) -> Result<Vec<Scored>> {
    let Position {
        board,
        side,
        scoring,
    } = &turn.position;
    let plays = evaluator.rank_plays(board, *side, dice, plies, scoring, cubeful)?;
    let plays = if plays.is_empty() {
        vec![evaluator.rank_position(board, *side, plies, scoring, cubeful)?]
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
        &turn.position.board,
        turn.position.side,
        plies,
        &turn.position.scoring,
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
        let position = RolloutPosition::new(
            turn.position.board,
            turn.position.side,
            &turn.position.scoring,
        );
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
            move |_, evaluator| rolled_out(evaluator, &position, &after, &settings, &control)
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

/// The deepest valuation of a legal play the search dropped, in play
/// feedback.
const FEEDBACK_DROPPED_PLIES: u32 = 2;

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
    let play = evaluator.rank_position(
        &board,
        turn.position.side,
        ply,
        &turn.position.scoring,
        cubeful,
    )?;
    let notation = turn.notation_to(after)?;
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

impl Backend for TachiSnapshot {
    const ENGINE: super::EngineId = super::EngineId::TachiAi;
    type Position = Position;
    type Loaded = Evaluator;

    fn version(&self) -> String {
        self.name()
    }

    fn home(&self) -> &str {
        &self.bgblitz_home
    }

    fn cubeless(&self) -> bool {
        self.cubeless
    }

    fn without_cube(self) -> Self {
        Self {
            cubeless: true,
            ..self
        }
    }

    fn load(&self) -> Result<Arc<Evaluator>> {
        load(self)
    }

    fn check_evaluation(evaluator: &Evaluator) -> Result<()> {
        check_evaluation(evaluator)
    }

    fn position(absolute: &[i32; 26], player: i32, cube: Cube, stake: Stake) -> Result<Position> {
        Ok(Position {
            board: Board::from_absolute(absolute)
                .map_err(|error| anyhow!("Invalid board: {error}"))?,
            side: side(player),
            scoring: scoring(cube, stake),
        })
    }

    fn checker_plays(
        &self,
        evaluator: &Evaluator,
        turn: &Turn,
        dice: (i32, i32),
        plies: i32,
        cubeful: bool,
    ) -> Result<Vec<Scored>> {
        checker_plays(evaluator, turn, dice, plies as u32, cubeful)
    }

    /// A play the search left out is valued alone at the depth the others
    /// reached.
    fn plays_including(
        &self,
        evaluator: &Evaluator,
        turn: &Turn,
        plies: i32,
        cubeful: bool,
        after: [i32; 26],
    ) -> Result<Vec<Scored>> {
        let dice = turn.dice.context("Missing dice")?;
        let mut scored = checker_plays(evaluator, turn, dice, plies as u32, cubeful)?;
        if !scored.iter().any(|s| s.after == after) {
            let ply = scored[0].candidate.plies.unwrap_or(plies) as u32;
            let played = value_position(evaluator, turn, ply, cubeful, after)?;
            let index = scored
                .iter()
                .position(|s| s.candidate.equity < played.candidate.equity)
                .unwrap_or(scored.len());
            scored.insert(index, played);
        }
        Ok(scored)
    }

    /// The plays the search keeps at `plies` carry the search's values, as in
    /// an analysis. A play the search drops is valued alone at
    /// [`FEEDBACK_DROPPED_PLIES`] at most and never above the weakest kept
    /// play: valuing each of them at the full depth takes tens of seconds for
    /// a doubles roll at 4-ply.
    fn legal_plays(
        &self,
        evaluator: &Evaluator,
        turn: &Turn,
        (d1, d2): (i32, i32),
        plies: i32,
        cubeful: bool,
    ) -> Result<Vec<LegalPlay>> {
        let depth = plies as u32;
        let mut boards: Vec<[i32; 26]> =
            crate::backgammon::checker_paths(&turn.absolute, turn.player, [d1, d2])?
                .into_iter()
                .map(|path| path.board)
                .collect();
        boards.sort_unstable();
        boards.dedup();
        let kept = checker_plays(evaluator, turn, (d1, d2), depth, cubeful)?;
        let weakest = kept
            .iter()
            .map(|play| play.candidate.equity)
            .fold(f64::INFINITY, f64::min);
        let mut plays: Vec<LegalPlay> = kept.into_iter().map(LegalPlay::from).collect();
        let dropped_depth = depth.min(FEEDBACK_DROPPED_PLIES);
        let Position { side, scoring, .. } = &turn.position;
        for after in boards {
            if plays.iter().any(|play| play.after == after) {
                continue;
            }
            let board = Board::from_absolute(&after)
                .map_err(|error| anyhow!("Invalid legal board: {error}"))?;
            let play = evaluator.rank_position(&board, *side, dropped_depth, scoring, cubeful)?;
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
    }

    fn cube_equities(
        &self,
        evaluator: &Evaluator,
        turn: &Turn,
        plies: i32,
    ) -> Result<CubeEquities> {
        cube_equities(evaluator, turn, plies as u32, self.enhanced)
    }

    /// The checker play BGBlitz's bot makes (`chooseMove` at `plies`: cubeless
    /// equity in money play, match equity in match play).
    fn choose_checker(
        &self,
        evaluator: &Evaluator,
        turn: &Turn,
        dice: (i32, i32),
        plies: i32,
        _cubeful: bool,
    ) -> Result<Option<[i32; 26]>> {
        let Position {
            board,
            side,
            scoring,
        } = &turn.position;
        let game = match scoring {
            Scoring::Money { .. } => None,
            Scoring::Match { game, .. } => Some(game),
        };
        let plays = evaluator.choose_move(board, *side, *side, dice, plies as u32, 1, game);
        Ok(plays.first().map(|play| play.position.to_absolute()))
    }

    fn choose_cube(&self, evaluator: &Evaluator, turn: &Turn, plies: i32) -> Result<CubeChoice> {
        let cube = analyze_cube(evaluator, turn, plies as u32, self.enhanced)?;
        ensure!(
            cube.no_double.is_some(),
            "TachiAI computed no cube decision for this position"
        );
        Ok(CubeChoice {
            double: cube.decision.is_double(),
            take: cube.decision.response == neondojo_tachiai::CubeResponse::Take,
        })
    }

    fn playing_on(
        &self,
        evaluator: &Evaluator,
        turn: &Turn,
        plies: i32,
        cubeful: bool,
    ) -> Result<f64> {
        if let Some(dice) = turn.dice {
            let plays = checker_plays(evaluator, turn, dice, plies as u32, cubeful)?;
            return Ok(plays[0].candidate.equity);
        }
        let cube = analyze_cube(evaluator, turn, plies as u32, self.enhanced)?;
        Ok(match &turn.position.scoring {
            Scoring::Money { .. } => cube.decision.cubeful,
            Scoring::Match { game, .. } => {
                game.emg(turn.position.side).to_money(cube.decision.cubeful)
            }
        })
    }

    fn match_resignation(
        _evaluator: &Evaluator,
        turn: &Turn,
        resigner: i32,
        level: i32,
    ) -> Result<f64> {
        match_resignation(turn, side(resigner), level)
    }
}

/// The EMG value to the player on roll of a resignation in match play.
fn match_resignation(turn: &Turn, resigner: Side, level: i32) -> Result<f64> {
    let Position { side, scoring, .. } = &turn.position;
    let Scoring::Match { game, .. } = scoring else {
        bail!("TachiAI has no match equity in money play");
    };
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
    let mwc = if *side == winner { mwc } else { 1.0 - mwc };
    Ok(game.emg(*side).to_money(mwc))
}

/// TachiAI bound to its saved installation.
pub type TachiEngine = InProcessEngine<TachiSnapshot>;

#[cfg(test)]
mod tests {
    use super::super::replay::PreparedMatch;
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
        assert!(matches!(
            money.position.scoring,
            Scoring::Money { jacoby: true, .. }
        ));
        let mid = crate::backgammon::ids::match_id(7, [3, 5], 2, 1, false, false, 1, [3, 1]);
        let turn = Turn::decode("4HPwATDgc/ABMA", &mid).unwrap();
        assert_eq!(turn.position.side, Side::Black);
        assert_eq!(turn.dice, Some((3, 1)));
        let Scoring::Match { game, owner } = &turn.position.scoring else {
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
            let Scoring::Match { game, .. } = &turn.position.scoring else {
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
        let cubeful = !engine.snapshot().cubeless;
        let dropped: Vec<(f64, f64)> = engine
            .run({
                let afters: Vec<[i32; 26]> =
                    plays[kept.len()..].iter().map(|play| play.after).collect();
                move |_, evaluator| {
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
    fn match_resignations_are_valued_in_emg() {
        let start = crate::backgammon::initial_board();
        let mid = crate::backgammon::ids::match_id(5, [0, 0], 1, 3, false, false, 0, [0, 0]);
        let game = Turn::decode(&crate::backgammon::ids::position_id(&start, 0), &mid).unwrap();
        // A single game is worth exactly one.
        let single = match_resignation(&game, Side::Black, 1).unwrap();
        let gammon = match_resignation(&game, Side::Black, 2).unwrap();
        assert!((single - 1.0).abs() < 1e-12, "{single}");
        assert!(gammon > single);
        let lost = match_resignation(&game, Side::White, 1).unwrap();
        assert!((lost + 1.0).abs() < 1e-12, "{lost}");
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
