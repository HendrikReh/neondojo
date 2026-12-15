use super::{NativeRequest, PlayPhase, external, neongammon, rules_process::RulesProcess};
use crate::imported_analysis::neongammon::{RetainedChecker, retain};
use crate::{
    engine::Engine,
    engines::{AnalysisEngine, DuelWorkers, EngineCost},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

pub(crate) struct GameDice {
    pub opening: Vec<[u8; 2]>,
    pub turns: Vec<[u8; 2]>,
}

pub(super) const ACTION_LIMIT: u32 = 4096;

impl GameDice {
    pub(super) fn rng_file(&self) -> Result<Vec<u8>> {
        ensure!(!self.opening.is_empty(), "Missing scheduled opening roll");
        self.opening
            .iter()
            .chain(&self.turns)
            .flatten()
            .map(|&die| {
                ensure!((1..=6).contains(&die), "Invalid scheduled die");
                Ok(b'0' + die)
            })
            .collect()
    }

    /// Native rolls may reverse the two dice. Validate the complete played
    /// prefix and reject a rewind, including use of GNUbg's end-of-file repeat.
    fn verify_turns(&self, rolls: &[[u8; 2]], consumed: usize) -> Result<usize> {
        let (opening, turns) = rolls.split_first().context("Missing played opening roll")?;
        ensure!(
            Some(sorted(*opening)) == self.opening.last().copied().map(sorted),
            "Game changed the opening roll"
        );
        ensure!(
            (consumed..=self.turns.len()).contains(&turns.len())
                && turns.iter().copied().map(sorted).eq(self
                    .turns
                    .iter()
                    .copied()
                    .take(turns.len())
                    .map(sorted)),
            "Game did not use the scheduled turn rolls"
        );
        Ok(turns.len())
    }
}

/// One duel unit: a point match with the cube, or a block of independent
/// cubeless money games without the Jacoby rule in one native session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DuelUnit {
    Match { length: i32 },
    MoneyCubeless { games: i32 },
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct GameProgress {
    pub completed_games: i32,
    pub scores: [i32; 2],
    pub unit_finished: bool,
}

/// Durable state at the end of one verified game, in native side order.
#[derive(Serialize, Deserialize)]
pub(crate) struct GameCheckpoint {
    pub progress: GameProgress,
    native_id: String,
    actions: usize,
    outcomes: Option<[[i32; 3]; 2]>,
    costs: [Option<SideCost>; 2],
    /// Global action ordinals and evaluations added by this game only.
    pub(crate) evaluations: Vec<(usize, RetainedChecker)>,
}

/// The latest game with the reconstructed SGF and accumulated evaluations.
pub(crate) struct SavedGame {
    pub sgf: String,
    pub state: GameCheckpoint,
}

impl SavedGame {
    pub async fn into_sgf(self) -> Result<String> {
        retained_sgf(self.sgf, self.state.evaluations).await
    }
}

pub(crate) struct DuelPlayback<'a> {
    pub rules: &'a Engine,
    pub sides: [(&'a AnalysisEngine, i32); 2],
    pub unit: DuelUnit,
    pub swapped: bool,
}

pub(crate) struct FinishedMatch {
    /// Match score, or total points won in a money block, per native player.
    pub scores: [i32; 2],
    pub games: i32,
    pub sgf: String,
    /// Money blocks only: games won per native player as single, gammon and
    /// backgammon.
    pub outcomes: Option<[[i32; 3]; 2]>,
    /// Per native player; `None` when an engine step reported no cost.
    pub costs: [Option<SideCost>; 2],
}

/// Engine work of one side over a whole match. `moves` counts the side's
/// checker turns, including forced moves and passes; cube decisions add cost
/// but no moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SideCost {
    pub cost: EngineCost,
    pub moves: i32,
}

/// Accumulates measured engine work per native player during one match.
struct CostMeter {
    totals: [Option<EngineCost>; 2],
}

impl CostMeter {
    fn new() -> Self {
        Self {
            totals: [Some(EngineCost::default()); 2],
        }
    }

    fn add(&mut self, side: usize, cost: Option<EngineCost>) {
        if let Some(total) = self.totals.get_mut(side) {
            *total = total.zip(cost).map(|(mut total, cost)| {
                total += cost;
                total
            });
        }
    }

    fn add_native(&mut self, snapshot: &super::NativeSnapshot, bots: [bool; 2]) {
        for (side, &native) in bots.iter().enumerate() {
            if native {
                self.add(side, snapshot.bot_costs.map(|costs| costs[side]));
            }
        }
    }

    fn finish(&self, history: &[super::PlayHistory]) -> [Option<SideCost>; 2] {
        std::array::from_fn(|side| {
            self.totals[side].map(|cost| SideCost {
                cost,
                moves: checker_turns(history, side),
            })
        })
    }
}

fn checker_turns(history: &[super::PlayHistory], side: usize) -> i32 {
    let count = history
        .iter()
        .filter(|record| {
            usize::try_from(record.player).is_ok_and(|player| player == side)
                && !matches!(
                    record.notation.as_str(),
                    "double" | "take" | "drop" | "resign"
                )
        })
        .count();
    i32::try_from(count).unwrap_or(i32::MAX)
}

#[cfg(test)]
pub(crate) async fn play(
    rules: &Engine,
    bots: [&AnalysisEngine; 2],
    depths: [i32; 2],
    unit: DuelUnit,
    dice: impl Fn(i32) -> Result<GameDice>,
) -> Result<FinishedMatch> {
    let workers = DuelWorkers::new(bots.map(|bot| match bot {
        AnalysisEngine::NeonGammon(bot) => Some(bot.snapshot()),
        AnalysisEngine::Gnubg(_) | AnalysisEngine::TachiAi(_) | AnalysisEngine::PureTd(_) => None,
    }));
    let sides = std::array::from_fn(|side| (bots[side], depths[side]));
    let finished = play_with_workers(
        DuelPlayback {
            rules,
            sides,
            unit,
            swapped: false,
        },
        &workers,
        None,
        dice,
        |_, _, _| async { Ok(()) },
    )
    .await;
    let shutdown = workers.shutdown().await;
    finished.and_then(|match_result| shutdown.map(|()| match_result))
}

/// Only a GNUbg participant needs its own process. Local games retain the
/// current game's history and use checkpoint offsets for the full recording.
enum DuelRules {
    Local(Box<super::table::Table>),
    Gnu(Box<RulesProcess>),
}

impl DuelRules {
    async fn execute(
        self,
        request: &NativeRequest<'_>,
        schedule: &GameDice,
    ) -> Result<(Self, super::NativeSnapshot, String)> {
        match self {
            Self::Gnu(process) => {
                let (process, snapshot, sgf) = process.execute(request).await?;
                Ok((Self::Gnu(Box::new(process)), snapshot, sgf))
            }
            Self::Local(mut table) => {
                let mut step = *request;
                if step.action == "roll" {
                    let index = table
                        .rolls
                        .len()
                        .checked_sub(1)
                        .context("Missing opening roll")?;
                    step.manual_dice = Some(
                        schedule
                            .turns
                            .get(index)
                            .context("Duel dice exhausted")?
                            .map(i32::from),
                    );
                }
                let snapshot = table.step(&step).await?;
                Ok((Self::Local(table), snapshot, String::new()))
            }
        }
    }

    async fn finish(self, sgf: String) -> Result<String> {
        match self {
            Self::Gnu(process) => {
                process.finish().await?;
                Ok(sgf)
            }
            Self::Local(table) => Ok(table.recording()),
        }
    }
}

pub(crate) async fn play_with_workers<F: Future<Output = Result<()>>>(
    playback: DuelPlayback<'_>,
    workers: &DuelWorkers<'_>,
    resume: Option<SavedGame>,
    dice: impl Fn(i32) -> Result<GameDice>,
    mut save_game: impl FnMut(&str, &str, &GameCheckpoint) -> F,
) -> Result<FinishedMatch> {
    let DuelPlayback {
        rules,
        sides,
        unit,
        swapped,
    } = playback;
    let (length, last_game, cubeless) = match unit {
        // In a point match each completed game awards at least one point.
        DuelUnit::Match { length } => (length, 2 * length - 1, false),
        DuelUnit::MoneyCubeless { games } => (0, games, true),
    };
    let local = sides.iter().all(|(bot, _)| !bot.id().is_rules_engine());
    let mut action_offset = 0;
    let mut move_offset = [0; 2];
    if local && let Some(previous) = &resume {
        action_offset = previous.state.actions;
        move_offset = previous.state.costs.map(|side| side.map_or(0, |s| s.moves));
    }
    let (mut saved, mut progress, mut outcomes, mut meter, mut checker_evaluations) = match resume {
        Some(SavedGame { sgf, state }) => {
            let progress = state.progress;
            ensure!(
                (1..=last_game).contains(&progress.completed_games)
                    && (progress.completed_games < last_game || progress.unit_finished)
                    && state.outcomes.is_some() == cubeless,
                "Invalid saved duel game checkpoint"
            );
            if progress.unit_finished {
                return finish_match(sgf, state).await;
            }
            (
                Some((state.native_id, sgf)),
                progress,
                state.outcomes,
                CostMeter {
                    totals: state.costs.map(|side| side.map(|cost| cost.cost)),
                },
                state.evaluations,
            )
        }
        None => (
            None,
            GameProgress::default(),
            cubeless.then_some([[0; 3]; 2]),
            CostMeter::new(),
            Vec::new(),
        ),
    };
    let match_bots = Some(sides.map(|(bot, depth)| {
        // The rules engine plays its own turns; other bots yield to it.
        bot.id().is_rules_engine().then_some(depth)
    }));
    let native_bots = match_bots.map_or([false; 2], |bots| bots.map(|depth| depth.is_some()));
    for game in progress.completed_games + 1..=last_game {
        let schedule = dice(game)?;
        let mut evaluations = Vec::new();
        let (snapshot, sgf) = crate::engine::with_shared_access(async {
            let request = NativeRequest {
                new: saved.is_none(),
                external_bot: true,
                human_vs_human: false,
                manual_dice_mode: false,
                manual_dice: None,
                accept_resignation: None,
                human_player: 0,
                match_length: length,
                plies: 1,
                native_id: saved.as_ref().map_or("", |(id, _)| id.as_str()),
                action: "opening_roll",
                notation: None,
                resign_level: None,
                match_bots,
                cubeless,
            };
            let mut batches = workers.begin_game_sides(swapped).await?;
            let process = if local {
                DuelRules::Local(Box::new(super::table::Table::open(
                    length,
                    progress.scores,
                    game,
                    saved.as_ref().map_or("", |(_, sgf)| sgf.as_str()),
                    cubeless,
                    schedule
                        .opening
                        .iter()
                        .map(|roll| roll.map(i32::from))
                        .collect(),
                )?))
            } else {
                DuelRules::Gnu(Box::new(
                    RulesProcess::start_with_dice(
                        rules,
                        saved.as_ref().map(|(_, sgf)| sgf.as_str()),
                        Some(&schedule),
                    )
                    .await?,
                ))
            };
            let (mut process, mut snapshot, _) = process.execute(&request, &schedule).await?;
            ensure!(snapshot.game_no == game, "Unexpected native game number");
            let native_opening = snapshot
                .opening
                .as_ref()
                .context("Missing native opening")?;
            ensure!(
                native_opening
                    .rolls
                    .iter()
                    .copied()
                    .eq(schedule.opening.iter().map(|roll| roll.map(i32::from))),
                "Game did not use the scheduled opening rolls"
            );
            let mut consumed = 0;
            let mut choice = ("start_opening_move", None);
            for _ in 0..ACTION_LIMIT {
                let step = NativeRequest {
                    new: false,
                    native_id: &snapshot.native_id,
                    action: choice.0,
                    notation: choice.1.as_deref(),
                    ..request
                };
                let sgf;
                (process, snapshot, sgf) = process.execute(&step, &schedule).await?;
                meter.add_native(&snapshot, native_bots);
                consumed = schedule.verify_turns(&snapshot.match_rolls, consumed)?;
                if matches!(snapshot.phase, PlayPhase::MatchOver | PlayPhase::GameOver) {
                    let sgf = process.finish(sgf).await?;
                    batches.finish().await?;
                    return Ok((snapshot, sgf));
                }
                let side = usize::try_from(snapshot.player)?;
                let chosen = match sides.get(side) {
                    Some((AnalysisEngine::NeonGammon(bot), _)) => {
                        let mut chosen = neongammon::choose(
                            bot,
                            &snapshot,
                            false,
                            Some(batches.for_side(side)?),
                        )
                        .await?;
                        if let Some(candidates) = chosen.checker.take() {
                            evaluations.push((
                                action_offset + snapshot.history.len(),
                                RetainedChecker::new(
                                    snapshot.native_id.clone(),
                                    bot.snapshot(),
                                    candidates,
                                ),
                            ));
                        }
                        chosen
                    }
                    Some((AnalysisEngine::TachiAi(bot), plies)) => {
                        external::choose_tachiai(bot, *plies, &snapshot).await?
                    }
                    Some((AnalysisEngine::PureTd(bot), plies)) => {
                        external::choose_puretd(bot, *plies, &snapshot).await?
                    }
                    _ => anyhow::bail!("GNUbg did not yield to an external engine"),
                };
                meter.add(side, chosen.cost);
                choice = (chosen.action, chosen.notation);
            }
            anyhow::bail!("Match game action limit exceeded")
        })
        .await?;
        let finished = if let Some(counts) = outcomes.as_mut() {
            ensure!(
                matches!(snapshot.phase, PlayPhase::GameOver),
                "Unexpected money match end"
            );
            record_money_game(counts, progress.scores, snapshot.scores)?;
            game == last_game
        } else {
            matches!(snapshot.phase, PlayPhase::MatchOver)
        };
        progress = GameProgress {
            completed_games: game,
            scores: snapshot.scores,
            unit_finished: finished,
        };
        let mut costs = meter.finish(&snapshot.history);
        let actions = action_offset + snapshot.history.len();
        if local {
            action_offset = actions;
            for (offset, side) in move_offset.iter_mut().zip(&mut costs) {
                if let Some(side) = side {
                    side.moves += *offset;
                    *offset = side.moves;
                }
            }
        }
        let mut checkpoint = GameCheckpoint {
            actions,
            progress,
            native_id: snapshot.native_id,
            outcomes,
            costs,
            evaluations,
        };
        let previous_sgf = saved.as_ref().map_or("", |(_, sgf)| sgf.as_str());
        save_game(previous_sgf, &sgf, &checkpoint).await?;
        checker_evaluations.append(&mut checkpoint.evaluations);
        if finished {
            checkpoint.evaluations = checker_evaluations;
            return finish_match(sgf, checkpoint).await;
        }
        saved = Some((checkpoint.native_id, sgf));
    }
    anyhow::bail!("Match game limit exceeded")
}

async fn finish_match(sgf: String, state: GameCheckpoint) -> Result<FinishedMatch> {
    Ok(FinishedMatch {
        scores: state.progress.scores,
        games: state.progress.completed_games,
        outcomes: state.outcomes,
        costs: state.costs,
        sgf: retained_sgf(sgf, state.evaluations).await?,
    })
}

async fn retained_sgf(sgf: String, evaluations: Vec<(usize, RetainedChecker)>) -> Result<String> {
    tokio::task::spawn_blocking(move || retain(&sgf, evaluations)).await?
}

/// Classifies one finished cubeless money game from the session score change:
/// exactly one side gains 1, 2 or 3 points.
fn record_money_game(
    outcomes: &mut [[i32; 3]; 2],
    before: [i32; 2],
    after: [i32; 2],
) -> Result<()> {
    let gained = [after[0] - before[0], after[1] - before[1]];
    let (winner, points) = match gained {
        [points, 0] => (0, points),
        [0, points] => (1, points),
        _ => anyhow::bail!("Unexpected cubeless money game result {gained:?}"),
    };
    ensure!(
        (1..=3).contains(&points),
        "Unexpected cubeless money game value {points}"
    );
    outcomes[winner][points as usize - 1] += 1;
    Ok(())
}

fn sorted([first, second]: [u8; 2]) -> [u8; 2] {
    [first.max(second), first.min(second)]
}

#[cfg(test)]
mod tests {
    use super::{CostMeter, EngineCost, SideCost};
    use crate::play::PlayHistory;

    fn record(player: i32, notation: &str) -> PlayHistory {
        PlayHistory {
            player,
            dice: vec![],
            notation: notation.into(),
        }
    }

    #[test]
    fn scheduled_rolls_include_opening_ties_and_never_rewind_or_wrap() {
        let mut dice = super::GameDice {
            opening: vec![[3, 3], [2, 6]],
            turns: vec![[5, 2], [4, 4]],
        };
        assert_eq!(dice.rng_file().unwrap(), b"33265244");
        let first = [[6, 2], [2, 5]];
        assert_eq!(dice.verify_turns(&first, 0).unwrap(), 1);
        assert_eq!(dice.verify_turns(&first, 1).unwrap(), 1);
        assert_eq!(dice.verify_turns(&[[2, 6], [5, 2], [4, 4]], 1).unwrap(), 2);
        for rolls in [
            vec![],
            vec![[2, 6]],
            vec![[3, 3], [5, 2]],
            vec![[2, 6], [2, 4]],
            vec![[2, 6], [2, 5], [4, 4], [3, 3]],
        ] {
            assert!(dice.verify_turns(&rolls, 1).is_err());
        }
        dice.turns[0][0] = 7;
        assert!(dice.rng_file().is_err());
        dice.opening.clear();
        assert!(dice.rng_file().is_err());
    }

    #[test]
    fn money_games_are_classified_by_the_winners_score_gain() {
        let mut outcomes = [[0; 3]; 2];
        super::record_money_game(&mut outcomes, [0, 0], [2, 0]).unwrap();
        super::record_money_game(&mut outcomes, [2, 0], [2, 3]).unwrap();
        super::record_money_game(&mut outcomes, [2, 3], [3, 3]).unwrap();
        assert_eq!(outcomes, [[1, 1, 0], [0, 0, 1]]);
        for after in [[2, 3], [3, 4], [6, 3], [2, 7]] {
            assert!(super::record_money_game(&mut outcomes, [2, 3], after).is_err());
        }
    }

    #[test]
    fn cost_meter_counts_checker_turns_and_drops_unmeasured_sides() {
        let cost = |cpu_us, wall_us| Some(EngineCost { cpu_us, wall_us });
        let mut meter = CostMeter::new();
        meter.add(0, cost(300, 200));
        meter.add(0, cost(100, 50));
        meter.add(1, cost(10, 10));
        // One unreported external decision makes the whole side unmeasured.
        meter.add(1, None);
        let history = [
            record(0, "8/5 6/5"),
            record(1, "double"),
            record(0, "take"),
            record(1, "pass"),
            record(0, "13/7"),
            record(1, "24/18"),
            record(0, "resign"),
        ];
        assert_eq!(
            meter.finish(&history),
            [
                Some(SideCost {
                    cost: EngineCost {
                        cpu_us: 400,
                        wall_us: 250,
                    },
                    moves: 2,
                }),
                None,
            ]
        );
    }
}
