//! The analysis and bot-play driver shared by the engines that run in this
//! process on NeonDojo's own search calls: PureTD and TachiAI.
//!
//! The driver owns what does not depend on the engine: decoding a decision,
//! checking depths and dice, walking a recorded game, grading the played move
//! and valuing resignations. An adapter implements [`Backend`] on its saved
//! snapshot and converts boards, scores and plies for its engine calls.

use super::EngineId;
use super::game::{checker_decision, cube_action, cube_decision, promote_tied_played};
use super::replay::{PreparedGame, PreparedMatch};
use crate::backgammon::ids::{Field, MatchId};
use crate::engine::{Analysis, Candidate, CubeEquities};
use crate::match_analysis::{AnalyzedGame, Decision, requires_cube_analysis, unavailable_decision};
use anyhow::{Context as _, Result, bail, ensure};
use std::sync::Arc;
use std::time::Duration;

/// The doubling cube of a decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cube {
    pub value: i32,
    /// The owning player; `None` is a centred cube.
    pub owner: Option<i32>,
}

/// What a decision is played for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stake {
    Money {
        jacoby: bool,
    },
    Match {
        /// Points each player still needs.
        away: [i32; 2],
        crawford: bool,
    },
}

/// A decision decoded from its GNUbg IDs, with the engine's own view of it.
pub(crate) struct Turn<B: Backend> {
    /// The absolute board (`neondojo-rules`).
    pub absolute: [i32; 26],
    pub player: i32,
    pub dice: Option<(i32, i32)>,
    pub can_double: bool,
    pub cube: Cube,
    pub stake: Stake,
    pub position: B::Position,
}

impl<B: Backend> Turn<B> {
    pub fn decode(position_id: &str, match_id: &str) -> Result<Self> {
        let absolute: [i32; 26] = crate::backgammon::ids::decode_board(position_id, match_id)?
            .try_into()
            .ok()
            .context("Invalid board length")?;
        Self::at(absolute, match_id)
    }

    /// `absolute` in the context of `match_id`.
    pub fn at(absolute: [i32; 26], match_id: &str) -> Result<Self> {
        let name = B::ENGINE.display_name();
        let id = MatchId::decode(match_id).context("Invalid GNUbg Match ID")?;
        ensure!(
            id.get(Field::GAME_STATE) == 1,
            "{name} requires an active game"
        );
        ensure!(
            id.get(Field::RESIGNED) == 0,
            "{name} cannot evaluate a resignation"
        );
        let player = id.get(Field::ON_ROLL);
        let cube = Cube {
            value: 1 << id.get(Field::CUBE_LOG2),
            owner: match id.get(Field::CUBE_OWNER) {
                3 => None,
                owner @ (0 | 1) => Some(owner),
                _ => bail!("Invalid cube owner"),
            },
        };
        let length = id.get(Field::LENGTH);
        let stake = if length == 0 {
            Stake::Money {
                jacoby: id.get(Field::NO_JACOBY) == 0,
            }
        } else {
            let scores = [id.get(Field::SCORE_0), id.get(Field::SCORE_1)];
            ensure!(
                scores.iter().all(|&score| score < length),
                "Match has already ended"
            );
            Stake::Match {
                away: scores.map(|score| length - score),
                crawford: id.is_crawford_game(),
            }
        };
        let dice = match (id.get(Field::DIE_0), id.get(Field::DIE_1)) {
            (0, 0) => None,
            (d1 @ 1..=6, d2 @ 1..=6) => Some((d1, d2)),
            _ => bail!("Invalid Match ID dice"),
        };
        Ok(Self {
            absolute,
            player,
            dice,
            can_double: id.can_double(player),
            cube,
            stake,
            position: B::position(&absolute, player, cube, stake)?,
        })
    }

    /// The notation of a legal path to the board `after`; "Cannot move" when
    /// the board is unchanged.
    pub fn notation_to(&self, after: [i32; 26]) -> Result<String> {
        if after == self.absolute {
            return Ok("Cannot move".into());
        }
        let path = self
            .dice
            .and_then(|(d1, d2)| {
                crate::backgammon::checker_paths(&self.absolute, self.player, [d1, d2]).ok()
            })
            .and_then(|paths| paths.into_iter().find(|path| path.board == after))
            .context("The played board is not a legal play")?;
        Ok(crate::backgammon::notation::format_play(
            &self.absolute,
            self.player,
            path.steps.iter().map(|&(from, to, _)| (from, to)),
        ))
    }

    /// What a resignation of `level` by `resigner` is worth to the player on
    /// roll, in [`Candidate::equity`]'s units: per cube in money play (a
    /// centred cube under the Jacoby rule counts it single), EMG in match
    /// play, where the engine's match equities value it.
    fn resignation_value(
        &self,
        resigner: i32,
        level: i32,
        in_match: impl FnOnce() -> Result<f64>,
    ) -> Result<f64> {
        let Stake::Money { jacoby } = self.stake else {
            return in_match();
        };
        let sign = if self.player == resigner { -1.0 } else { 1.0 };
        let points = if jacoby && self.cube.owner.is_none() {
            1
        } else {
            level
        };
        Ok(sign * f64::from(points))
    }
}

/// A valued checker play and the absolute board it leads to.
pub(crate) struct Scored {
    pub candidate: Candidate,
    pub after: [i32; 26],
}

/// A legal play's position and value, for play feedback.
pub(crate) struct LegalPlay {
    pub after: [i32; 26],
    pub equity: f64,
    pub probabilities: Vec<f64>,
}

impl From<Scored> for LegalPlay {
    fn from(play: Scored) -> Self {
        Self {
            after: play.after,
            equity: play.candidate.equity,
            probabilities: play.candidate.probabilities,
        }
    }
}

/// The bot's cube actions in a position: whether the player on roll doubles
/// (not "too good") and whether the opponent takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CubeChoice {
    pub double: bool,
    pub take: bool,
}

/// What an engine supplies to the driver, implemented on its saved snapshot.
///
/// Plies follow NeonDojo's convention and are checked by the driver. Equities
/// are from the view of the player on roll: per cube in money play, EMG at the
/// current cube in match play. `cubeful` is false for games without a cube.
pub(crate) trait Backend: Clone + Send + Sync + 'static {
    const ENGINE: EngineId;
    /// The decision as the engine sees it.
    type Position: Send + 'static;
    /// The loaded weights and tables.
    type Loaded: Send + Sync + 'static;

    /// The engine name and version saved with results.
    fn version(&self) -> String;
    fn home(&self) -> &str;
    fn cubeless(&self) -> bool;
    /// The same installation valuing checker plays without the cube.
    fn without_cube(self) -> Self;
    fn load(&self) -> Result<Arc<Self::Loaded>>;
    /// Fails unless the loaded files evaluate a real position plausibly.
    fn check_evaluation(loaded: &Self::Loaded) -> Result<()>;

    fn position(
        absolute: &[i32; 26],
        player: i32,
        cube: Cube,
        stake: Stake,
    ) -> Result<Self::Position>;

    /// The checker plays for `dice`, best first; a single "Cannot move" entry
    /// when no checker can move.
    fn checker_plays(
        &self,
        loaded: &Self::Loaded,
        turn: &Turn<Self>,
        dice: (i32, i32),
        plies: i32,
        cubeful: bool,
    ) -> Result<Vec<Scored>>;

    /// [`Self::checker_plays`] for the turn's dice with the play that leads to
    /// `after` among them, valued at the depth it is graded at.
    fn plays_including(
        &self,
        loaded: &Self::Loaded,
        turn: &Turn<Self>,
        plies: i32,
        cubeful: bool,
        after: [i32; 26],
    ) -> Result<Vec<Scored>>;

    /// Every legal play for `dice`; a forced pass gives the position as it
    /// stands.
    fn legal_plays(
        &self,
        loaded: &Self::Loaded,
        turn: &Turn<Self>,
        dice: (i32, i32),
        plies: i32,
        cubeful: bool,
    ) -> Result<Vec<LegalPlay>>;

    /// The cube equities of a player who can double.
    fn cube_equities(
        &self,
        loaded: &Self::Loaded,
        turn: &Turn<Self>,
        plies: i32,
    ) -> Result<CubeEquities>;

    /// The board after the bot's checker play; `None` when no checker can
    /// move.
    fn choose_checker(
        &self,
        loaded: &Self::Loaded,
        turn: &Turn<Self>,
        dice: (i32, i32),
        plies: i32,
        cubeful: bool,
    ) -> Result<Option<[i32; 26]>>;

    /// The bot's cube decision for a player who can double.
    fn choose_cube(
        &self,
        loaded: &Self::Loaded,
        turn: &Turn<Self>,
        plies: i32,
    ) -> Result<CubeChoice>;

    /// The equity of playing on, the best play's when the dice are rolled.
    fn playing_on(
        &self,
        loaded: &Self::Loaded,
        turn: &Turn<Self>,
        plies: i32,
        cubeful: bool,
    ) -> Result<f64>;

    /// The EMG value of a resignation in match play. The driver values a
    /// money resignation itself.
    fn match_resignation(
        loaded: &Self::Loaded,
        turn: &Turn<Self>,
        resigner: i32,
        level: i32,
    ) -> Result<f64>;
}

fn ranked(mut scored: Vec<Scored>) -> Vec<Candidate> {
    scored
        .iter_mut()
        .enumerate()
        .for_each(|(i, s)| s.candidate.rank = i as i32 + 1);
    scored.into_iter().map(|s| s.candidate).collect()
}

/// The ranked plays with the one leading to `after` among them, and its
/// index. An exact tie ranks the played move first.
fn with_played<B: Backend>(
    backend: &B,
    loaded: &B::Loaded,
    turn: &Turn<B>,
    plies: i32,
    cubeful: bool,
    after: [i32; 26],
) -> Result<(Vec<Candidate>, usize)> {
    let mut scored = backend.plays_including(loaded, turn, plies, cubeful, after)?;
    let played = promote_tied_played(
        &mut scored,
        |play| play.after == after,
        |play| play.candidate.equity,
    )
    .with_context(|| {
        format!(
            "{} omitted the played checker move",
            B::ENGINE.display_name()
        )
    })?;
    Ok((ranked(scored), played))
}

/// An in-process engine bound to its immutable saved snapshot.
#[derive(Clone, Debug)]
pub struct InProcessEngine<B> {
    snapshot: B,
}

impl<B> InProcessEngine<B> {
    pub fn new(snapshot: B) -> Self {
        Self { snapshot }
    }

    pub fn snapshot(&self) -> &B {
        &self.snapshot
    }
}

#[expect(
    private_bounds,
    reason = "the engine type is public in `AnalysisEngine`, its operations are not"
)]
impl<B: Backend> InProcessEngine<B> {
    pub(crate) fn version(&self) -> String {
        self.snapshot.version()
    }

    pub(crate) fn home(&self) -> &str {
        self.snapshot.home()
    }

    /// The same installation valuing checker plays without the cube.
    pub(crate) fn for_cubeless_checker(self) -> Self {
        Self::new(self.snapshot.without_cube())
    }

    pub(crate) fn check_depth(plies: i32) -> Result<()> {
        ensure!(
            B::ENGINE.depths("analysis").contains(&plies),
            "{} does not analyse at {plies}-ply",
            B::ENGINE.display_name()
        );
        Ok(())
    }

    /// A depth the engine plays at, in bot play or engine duels.
    pub(crate) fn check_play_depth(plies: i32) -> Result<()> {
        ensure!(
            B::ENGINE.depths("play").contains(&plies) || B::ENGINE.depths("duel").contains(&plies),
            "{} does not play at {plies}-ply",
            B::ENGINE.display_name()
        );
        Ok(())
    }

    /// Runs `work` on the blocking pool with the evaluator, loading it first.
    pub(super) async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&B, &B::Loaded) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let snapshot = self.snapshot.clone();
        tokio::task::spawn_blocking(move || work(&snapshot, &*snapshot.load()?))
            .await
            .with_context(|| format!("{} evaluation stopped", B::ENGINE.display_name()))?
    }

    /// The installation check: the saved files load and evaluate a real
    /// position.
    pub(crate) async fn verify(&self) -> Result<String> {
        self.run(|_, loaded| B::check_evaluation(loaded)).await?;
        Ok(self.version())
    }

    fn analysis(&self, plies: i32, candidates: Vec<Candidate>) -> Analysis {
        Analysis {
            engine: self.version(),
            plies,
            cube_enabled: Some(!self.snapshot.cubeless()),
            candidates,
        }
    }

    pub(crate) async fn analyze(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
        dice: Option<[i32; 2]>,
    ) -> Result<Analysis> {
        Self::check_depth(plies)?;
        let turn = Turn::<B>::decode(position_id, match_id)?;
        let dice = dice
            .map(|[d1, d2]| (d1, d2))
            .or(turn.dice)
            .with_context(needs_dice::<B>)?;
        ensure!(
            (1..=6).contains(&dice.0) && (1..=6).contains(&dice.1),
            "Invalid dice"
        );
        let cubeful = !self.snapshot.cubeless();
        let scored = self
            .run(move |backend, loaded| backend.checker_plays(loaded, &turn, dice, plies, cubeful))
            .await?;
        Ok(self.analysis(plies, ranked(scored)))
    }

    /// One analysis per roll, in the given order, reporting the number of
    /// evaluated rolls after each.
    pub(crate) async fn analyze_rolls<F>(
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

    pub(crate) async fn analyze_checker_choices(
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
            "Expected a forced pass but {} returned playable moves",
            B::ENGINE.display_name()
        );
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
        Self::check_depth(plies)?;
        let turn = Turn::<B>::decode(position_id, match_id)?;
        turn.dice.with_context(needs_dice::<B>)?;
        let cubeful = !self.snapshot.cubeless();
        let (candidates, played) = self
            .run(move |backend, loaded| with_played(backend, loaded, &turn, plies, cubeful, after))
            .await?;
        Ok((self.analysis(plies, candidates), played))
    }

    /// Every legal play for the dice in the Match ID, for play feedback, which
    /// grades every legal move.
    pub(crate) async fn legal_plays(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
    ) -> Result<Vec<LegalPlay>> {
        Self::check_depth(plies)?;
        let turn = Turn::<B>::decode(position_id, match_id)?;
        let dice = turn.dice.with_context(needs_dice::<B>)?;
        let cubeful = !self.snapshot.cubeless();
        self.run(move |backend, loaded| backend.legal_plays(loaded, &turn, dice, plies, cubeful))
            .await
    }

    fn ensure_cube(&self) -> Result<()> {
        ensure!(
            !self.snapshot.cubeless(),
            "A cubeless {} profile has no cube decisions",
            B::ENGINE.display_name()
        );
        Ok(())
    }

    async fn turn_cube(&self, turn: Turn<B>, plies: i32) -> Result<CubeEquities> {
        ensure!(turn.can_double, "The player on roll cannot double");
        self.run(move |backend, loaded| backend.cube_equities(loaded, &turn, plies))
            .await
    }

    /// Cube equities from the doubler's view, with the engine name and depth.
    pub(crate) async fn cube_equities(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
    ) -> Result<(String, i32, CubeEquities)> {
        Self::check_depth(plies)?;
        self.ensure_cube()?;
        let turn = Turn::decode(position_id, match_id)?;
        let equities = self.turn_cube(turn, plies).await?;
        Ok((self.version(), plies, equities))
    }

    /// The board after the bot's checker play for the dice in the Match ID, or
    /// `None` on a forced pass.
    pub(crate) async fn choose_checker(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
    ) -> Result<Option<[i32; 26]>> {
        Self::check_play_depth(plies)?;
        let turn = Turn::<B>::decode(position_id, match_id)?;
        let dice = turn
            .dice
            .with_context(|| format!("{} needs the dice to play", B::ENGINE.display_name()))?;
        let cubeful = !self.snapshot.cubeless();
        self.run(move |backend, loaded| backend.choose_checker(loaded, &turn, dice, plies, cubeful))
            .await
    }

    /// The bot's cube decision before the roll of the player on roll: the
    /// doubler, also while a double awaits the answer.
    pub(crate) async fn choose_cube(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
    ) -> Result<CubeChoice> {
        Self::check_play_depth(plies)?;
        self.ensure_cube()?;
        let turn = Turn::<B>::decode(position_id, match_id)?;
        ensure!(turn.can_double, "The player on roll cannot double");
        self.run(move |backend, loaded| backend.choose_cube(loaded, &turn, plies))
            .await
    }

    /// Whether the bot, `resigner`'s opponent, accepts a resignation of
    /// `level` (1 single, 2 gammon, 3 backgammon): when the points it is
    /// offered are worth at least the equity of playing on at `plies`.
    pub(crate) async fn accepts_resignation(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
        resigner: i32,
        level: i32,
    ) -> Result<bool> {
        Self::check_play_depth(plies)?;
        ensure!((1..=3).contains(&level), "Invalid resignation level");
        ensure!(matches!(resigner, 0 | 1), "Invalid resigning player");
        let id = MatchId::decode(match_id).context("Invalid GNUbg Match ID")?;
        ensure!(
            id.get(Field::DOUBLED) == 0,
            "Cannot resign with cube response pending"
        );
        let turn = Turn::<B>::decode(position_id, match_id)?;
        let cubeful = !self.snapshot.cubeless();
        self.run(move |backend, loaded| {
            let playing_on = backend.playing_on(loaded, &turn, plies, cubeful)?;
            let resigned = turn.resignation_value(resigner, level, || {
                B::match_resignation(loaded, &turn, resigner, level)
            })?;
            Ok(if turn.player == resigner {
                resigned <= playing_on
            } else {
                resigned >= playing_on
            })
        })
        .await
    }

    pub(crate) async fn analyze_game(
        &self,
        sgf: &str,
        game_no: i32,
        plies: i32,
    ) -> Result<AnalyzedGame> {
        self.analyze_game_with_limit(sgf, game_no, plies, Some(super::GAME_TIMEOUT))
            .await
    }

    pub(crate) async fn analyze_game_with_limit(
        &self,
        sgf: &str,
        game_no: i32,
        plies: i32,
        limit: Option<Duration>,
    ) -> Result<AnalyzedGame> {
        let replay = PreparedMatch::prepare(sgf.to_owned()).await?;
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
        Self::check_depth(plies)?;
        let game = replay.game(game_no)?;
        let cube_enabled = game.cube_rule.native_cube_enabled()?;
        ensure!(
            !(cube_enabled && self.snapshot.cubeless()),
            "Cubeless profile cannot analyze a cube-enabled game"
        );
        let work = self.game(game, plies, cube_enabled);
        match limit {
            Some(limit) => tokio::time::timeout(limit, work)
                .await
                .with_context(|| format!("{} game analysis timed out", B::ENGINE.display_name()))?,
            None => work.await,
        }
    }

    async fn game(
        &self,
        game: &PreparedGame,
        plies: i32,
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
                let turn = Turn::<B>::decode(&event.position_id, &event.match_id)?;
                if !checker && !turn.can_double {
                    // A recorded double with a dead cube: importers keep it,
                    // and neither engine's cube model has a decision for it.
                    // The double and its answer stay unevaluated and the game
                    // partial. Importers reject every other double
                    // `can_double` refuses (the Crawford game, the opponent's
                    // cube).
                    decisions.push(unavailable_decision(
                        event.player,
                        "cube",
                        &cube_action(event),
                    ));
                    continue;
                }
                let cube = self.turn_cube(turn, plies).await?;
                decisions.push(cube_decision(event, &cube)?);
            }
            if checker {
                checkers += 1;
                decisions.push(self.checker(event, plies, cube_enabled).await?);
            }
        }
        ensure!(
            checkers == game.positions.len(),
            "Incomplete {} game coverage",
            B::ENGINE.display_name()
        );
        game.analyzed(self.version(), decisions)
    }

    async fn checker(
        &self,
        event: &crate::import::sgf::SourceMove,
        plies: i32,
        cubeful: bool,
    ) -> Result<Decision> {
        let after: [i32; 26] = event
            .after_board
            .as_slice()
            .try_into()
            .context("Invalid played board")?;
        let mut turn = Turn::<B>::decode(&event.position_id, &event.match_id)?;
        let [d1, d2] = event.dice;
        turn.dice = Some((d1, d2));
        let (candidates, played) = self
            .run(move |backend, loaded| with_played(backend, loaded, &turn, plies, cubeful, after))
            .await?;
        let best = &candidates[0];
        let equities = (candidates[played].equity, best.equity);
        let mut result = checker_decision(event, &best.notation, equities);
        if result.played_equity.is_some() {
            result.checker_candidates = candidates;
        }
        Ok(result)
    }
}

fn needs_dice<B: Backend>() -> String {
    format!(
        "{} needs the dice to analyse checker plays",
        B::ENGINE.display_name()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backgammon::ids;

    /// An engine with fixed answers: every play is worth `play`, except the
    /// best, which is worth `best`.
    #[derive(Clone, Debug)]
    struct Fake {
        best: f64,
        play: f64,
        cubeless: bool,
    }

    const CHANCES: [f64; 6] = [0.6, 0.2, 0.1, 0.4, 0.15, 0.05];

    impl Backend for Fake {
        const ENGINE: EngineId = EngineId::PureTd;
        type Position = ();
        type Loaded = ();

        fn version(&self) -> String {
            "Fake".into()
        }
        fn home(&self) -> &str {
            ""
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
        fn load(&self) -> Result<Arc<()>> {
            Ok(Arc::new(()))
        }
        fn check_evaluation((): &()) -> Result<()> {
            Ok(())
        }
        fn position(_: &[i32; 26], _: i32, _: Cube, _: Stake) -> Result<()> {
            Ok(())
        }
        fn checker_plays(
            &self,
            (): &(),
            turn: &Turn<Self>,
            (d1, d2): (i32, i32),
            plies: i32,
            _: bool,
        ) -> Result<Vec<Scored>> {
            let mut boards: Vec<_> =
                crate::backgammon::checker_paths(&turn.absolute, turn.player, [d1, d2])?
                    .into_iter()
                    .map(|path| path.board)
                    .collect();
            boards.sort_unstable();
            boards.dedup();
            boards
                .into_iter()
                .enumerate()
                .map(|(index, after)| {
                    Ok(Scored {
                        candidate: Candidate {
                            rank: 0,
                            notation: turn.notation_to(after)?,
                            path: None,
                            equity: if index == 0 { self.best } else { self.play },
                            probabilities: CHANCES.to_vec(),
                            plies: Some(plies),
                        },
                        after,
                    })
                })
                .collect()
        }
        fn plays_including(
            &self,
            loaded: &(),
            turn: &Turn<Self>,
            plies: i32,
            cubeful: bool,
            _: [i32; 26],
        ) -> Result<Vec<Scored>> {
            let dice = turn.dice.context("Missing dice")?;
            self.checker_plays(loaded, turn, dice, plies, cubeful)
        }
        fn legal_plays(
            &self,
            loaded: &(),
            turn: &Turn<Self>,
            dice: (i32, i32),
            plies: i32,
            cubeful: bool,
        ) -> Result<Vec<LegalPlay>> {
            let plays = self.checker_plays(loaded, turn, dice, plies, cubeful)?;
            Ok(plays.into_iter().map(LegalPlay::from).collect())
        }
        fn cube_equities(&self, (): &(), _: &Turn<Self>, _: i32) -> Result<CubeEquities> {
            Ok(CubeEquities {
                jacoby_cash: None,
                no_double: 0.5,
                take: 0.75,
                pass: 1.0,
                probabilities: Some(CHANCES),
            })
        }
        fn choose_checker(
            &self,
            _: &(),
            _: &Turn<Self>,
            _: (i32, i32),
            _: i32,
            _: bool,
        ) -> Result<Option<[i32; 26]>> {
            Ok(None)
        }
        fn choose_cube(&self, (): &(), _: &Turn<Self>, _: i32) -> Result<CubeChoice> {
            bail!("unused")
        }
        fn playing_on(&self, (): &(), _: &Turn<Self>, _: i32, _: bool) -> Result<f64> {
            Ok(self.play)
        }
        fn match_resignation((): &(), _: &Turn<Self>, _: i32, _: i32) -> Result<f64> {
            bail!("unused")
        }
    }

    fn fake(best: f64, play: f64) -> InProcessEngine<Fake> {
        InProcessEngine::new(Fake {
            best,
            play,
            cubeless: false,
        })
    }

    #[tokio::test]
    async fn a_game_grades_checker_plays_doubles_and_answers() {
        let sgf = include_str!("../../../docs/user-guide/first-game.sgf");
        let game = fake(0.3, 0.1).analyze_game(sgf, 1, 1).await.unwrap();
        let cubes: Vec<_> = game.decisions.iter().filter(|d| d.kind == "cube").collect();
        let offer = cubes.iter().find(|d| d.played == "double").unwrap();
        assert_eq!(
            (offer.played_equity, offer.best_equity),
            (Some(0.75), Some(0.75))
        );
        let shown = offer.cube_evaluation.as_ref().unwrap();
        assert_eq!(shown.probabilities, Some(CHANCES));
        // The answer takes the responder's view: -0.75 beats -1.
        let answer = cubes
            .iter()
            .find(|d| matches!(d.played.as_str(), "take" | "drop"))
            .unwrap();
        assert_eq!(
            (answer.best.as_str(), answer.best_equity),
            ("take", Some(-0.75))
        );
        let shown = answer.cube_evaluation.as_ref().unwrap();
        assert_eq!(
            shown.probabilities,
            Some(crate::engine::flip_probabilities(CHANCES))
        );
        for checker in game.decisions.iter().filter(|d| d.kind == "checker") {
            assert_eq!(checker.checker_candidates[0].rank, 1);
            assert_eq!(checker.best_equity, Some(0.3));
        }
    }

    #[tokio::test]
    async fn an_exact_tie_ranks_the_played_move_first() {
        let pid = ids::position_id(&crate::backgammon::initial_board(), 0);
        let mid = ids::match_id(0, [0, 0], 1, 3, false, true, 0, [3, 1]);
        for (best, rank) in [(0.1, 1), (0.3, 3)] {
            let engine = fake(best, 0.1);
            let plays = engine.legal_plays(&pid, &mid, 1).await.unwrap();
            let after = plays[2].after;
            let (analysis, played) = engine.analyze_played(&pid, &mid, 1, after).await.unwrap();
            assert_eq!(analysis.candidates.len(), plays.len());
            assert_eq!(analysis.candidates[played].rank, rank);
        }
    }

    #[test]
    fn money_resignations_count_points_per_cube() {
        let start = crate::backgammon::initial_board();
        let value = |jacoby, owner, resigner, level| {
            let cube = if owner == 3 { 1 } else { 2 };
            let mid = ids::match_id(0, [0, 0], cube, owner, false, jacoby, 0, [0, 0]);
            Turn::<Fake>::decode(&ids::position_id(&start, 0), &mid)
                .unwrap()
                .resignation_value(resigner, level, || bail!("money play"))
                .unwrap()
        };
        assert_eq!(value(false, 3, 1, 2), 2.0);
        assert_eq!(value(false, 3, 0, 3), -3.0);
        // The Jacoby rule counts a centred-cube gammon single.
        assert_eq!(value(true, 3, 1, 2), 1.0);
        assert_eq!(value(true, 0, 1, 2), 2.0);
    }

    #[test]
    fn unusable_decisions_are_refused() {
        let start = crate::backgammon::initial_board();
        let error = |mid: &str| Turn::<Fake>::at(start, mid).err().unwrap().to_string();
        let ended = ids::match_id(5, [5, 0], 1, 3, false, false, 0, [3, 1]);
        assert_eq!(error(&ended), "Match has already ended");
        assert_eq!(error("bad"), "Invalid GNUbg Match ID");
    }
}
