//! Native bots select actions against the shared Rust rules.
use super::{
    NativeRequest, NativeSnapshot, PlayPhase, PlaySession,
    neongammon::{self, ChosenAction},
    table::Table,
};
use crate::engines::{NeonGammonEngine, PureTdEngine, TachiEngine};
use anyhow::{Context, Result, bail, ensure};
use std::time::Duration;

const TURN_TIMEOUT: Duration = Duration::from_secs(180);

/// The engine that decides a bot's turns.
pub(crate) enum ExternalBot<'a> {
    NeonGammon(&'a NeonGammonEngine),
    /// TachiAI and the depth it plays at.
    TachiAi(&'a TachiEngine, i32),
    /// PureTD and the depth it plays at (NeonDojo 1-3 ply).
    PureTd(&'a PureTdEngine, i32),
}

impl ExternalBot<'_> {
    fn name(&self) -> &'static str {
        match self {
            Self::NeonGammon(_) => "NeonGammon",
            Self::TachiAi(engine, _) => engine.snapshot().provider().display_name(),
            Self::PureTd(..) => "PureTD",
        }
    }

    async fn accepts_resignation(
        &self,
        position_id: &str,
        match_id: &str,
        resigner: i32,
        level: i32,
    ) -> Result<bool> {
        match self {
            Self::NeonGammon(bot) => bot.accepts_resignation(position_id, match_id, level).await,
            Self::TachiAi(bot, plies) => {
                bot.accepts_resignation(position_id, match_id, *plies, resigner, level)
                    .await
            }
            Self::PureTd(bot, plies) => {
                bot.accepts_resignation(position_id, match_id, *plies, resigner, level)
                    .await
            }
        }
    }
}

/// TachiAI's action at `snapshot`: BGBlitz's checker play, matched to one
/// of the legal moves, or its cube action. TachiAI reports no engine
/// cost and no retained candidates.
pub(super) async fn choose_tachiai(
    bot: &TachiEngine,
    plies: i32,
    snapshot: &NativeSnapshot,
) -> Result<ChosenAction> {
    let (position, context) = snapshot
        .native_id
        .split_once(':')
        .context("Invalid native ID")?;
    let (action, notation) = match snapshot.phase {
        PlayPhase::Move => match bot.choose_checker(position, context, plies).await? {
            None => {
                ensure!(
                    snapshot.legal_moves.is_empty(),
                    "TachiAI found no checker play where the position has legal moves"
                );
                ("pass", None)
            }
            Some(after) => {
                let index = snapshot
                    .legal_moves
                    .iter()
                    .position(|choice| {
                        super::native_move_board(
                            &snapshot.board,
                            snapshot.player,
                            &snapshot.dice,
                            choice,
                        )
                        .is_ok_and(|board| board == after)
                    })
                    .with_context(|| {
                        format!(
                            "TachiAI's checker play is absent from the legal moves for {} \
                             (player {}, dice {:?})",
                            snapshot.native_id, snapshot.player, snapshot.dice
                        )
                    })?;
                ("move", Some(snapshot.legal_moves[index].notation.clone()))
            }
        },
        PlayPhase::Roll if !snapshot.can_double => ("roll", None),
        PlayPhase::Roll => {
            let cube = bot.choose_cube(position, context, plies).await?;
            (if cube.double { "double" } else { "roll" }, None)
        }
        PlayPhase::DoubleResponse => {
            let cube = bot.choose_cube(position, context, plies).await?;
            (if cube.take { "take" } else { "drop" }, None)
        }
        _ => bail!("Unexpected TachiAI turn phase"),
    };
    Ok(ChosenAction {
        action,
        notation,
        checker: None,
        cost: None,
    })
}

/// PureTD's action at `snapshot`: PureTD's checker play, matched to one of
/// the legal moves, or its cube action. PureTD reports no engine cost and
/// no retained candidates.
pub(super) async fn choose_puretd(
    bot: &PureTdEngine,
    plies: i32,
    snapshot: &NativeSnapshot,
) -> Result<ChosenAction> {
    let (position, context) = snapshot
        .native_id
        .split_once(':')
        .context("Invalid native ID")?;
    let (action, notation) = match snapshot.phase {
        PlayPhase::Move => match bot.choose_checker(position, context, plies).await? {
            None => {
                ensure!(
                    snapshot.legal_moves.is_empty(),
                    "PureTD found no checker play where the position has legal moves"
                );
                ("pass", None)
            }
            Some(after) => {
                let index = snapshot
                    .legal_moves
                    .iter()
                    .position(|choice| {
                        super::native_move_board(
                            &snapshot.board,
                            snapshot.player,
                            &snapshot.dice,
                            choice,
                        )
                        .is_ok_and(|board| board == after)
                    })
                    .with_context(|| {
                        format!(
                            "PureTD's checker play is absent from the legal moves for {} \
                             (player {}, dice {:?})",
                            snapshot.native_id, snapshot.player, snapshot.dice
                        )
                    })?;
                ("move", Some(snapshot.legal_moves[index].notation.clone()))
            }
        },
        PlayPhase::Roll if !snapshot.can_double => ("roll", None),
        PlayPhase::Roll => {
            let cube = bot.choose_cube(position, context, plies).await?;
            (if cube.double { "double" } else { "roll" }, None)
        }
        PlayPhase::DoubleResponse => {
            let cube = bot.choose_cube(position, context, plies).await?;
            (if cube.take { "take" } else { "drop" }, None)
        }
        _ => bail!("Unexpected PureTD turn phase"),
    };
    Ok(ChosenAction {
        action,
        notation,
        checker: None,
        cost: None,
    })
}

/// Applies the human's `action`, then plays the bot's turns until
/// the human is to act or the game ends.
#[allow(clippy::too_many_arguments)]
pub(super) async fn advance(
    session: &PlaySession,
    bot: &ExternalBot<'_>,
    previous: Option<(&str, &str)>,
    action: &str,
    notation: Option<&str>,
    resign_level: Option<i32>,
    manual_dice: Option<[i32; 2]>,
) -> Result<(NativeSnapshot, String)> {
    let name = bot.name();
    crate::engine::with_shared_access_timeout(TURN_TIMEOUT, async {
        let accept_resignation = if action == "resign" {
            Some(
                bot.accepts_resignation(
                    &session.position.position_id,
                    &session.position.gnubg_match_id,
                    session.human_player,
                    resign_level.context("Resignation level is missing")?,
                )
                .await?,
            )
        } else {
            None
        };
        let request = NativeRequest {
            new: previous.is_none(),
            external_bot: true,
            human_vs_human: false,
            manual_dice_mode: session.manual_dice,
            manual_dice,
            accept_resignation,
            human_player: session.human_player,
            match_length: session.match_length,
            plies: 1,
            native_id: previous.map_or("", |(_, id)| id),
            action,
            notation,
            resign_level,
            match_bots: None,
            cubeless: false,
        };
        let mut table = Table::live(session, previous, &request)?;
        let mut snapshot = table.step(&request).await?;
        if action == "opening_roll" || snapshot.resignation_declined {
            return Ok((snapshot, table.recording()));
        }
        // A pass can leave the bot on roll again after a blocked human turn, but
        // every completed checker turn ordinarily yields; bound the full chain.
        for _ in 0..32 {
            if snapshot.player == session.human_player
                || matches!(snapshot.phase, PlayPhase::GameOver | PlayPhase::MatchOver)
            {
                return Ok((snapshot, table.recording()));
            }
            let (action, notation) = match (bot, session.engine.difficulty) {
                (ExternalBot::NeonGammon(neongammon), Some(difficulty)) => {
                    neongammon::choose_difficulty(
                        neongammon,
                        &snapshot,
                        difficulty,
                        neongammon::decision_seed(session, &snapshot),
                    )
                    .await?
                }
                (ExternalBot::NeonGammon(neongammon), None) => {
                    let choice =
                        neongammon::choose(neongammon, &snapshot, session.engine.top_two, None)
                            .await?;
                    (choice.action, choice.notation)
                }
                (ExternalBot::TachiAi(tachiai, plies), _) => {
                    let choice = choose_tachiai(tachiai, *plies, &snapshot).await?;
                    (choice.action, choice.notation)
                }
                (ExternalBot::PureTd(puretd, plies), _) => {
                    let choice = choose_puretd(puretd, *plies, &snapshot).await?;
                    (choice.action, choice.notation)
                }
            };
            // In manual-dice mode, never draw random dice for the bot:
            // once the bot declines to double (or cannot double), yield at Roll
            // so the user enters the bot's dice.
            if session.manual_dice && action == "roll" {
                snapshot.can_double = false;

                return Ok((snapshot, table.recording()));
            }
            let request = NativeRequest {
                new: false,
                external_bot: true,
                human_vs_human: false,
                manual_dice_mode: session.manual_dice,
                manual_dice: None,
                accept_resignation: None,
                human_player: session.human_player,
                match_length: session.match_length,
                plies: 1,
                native_id: &snapshot.native_id,
                action,
                notation: notation.as_deref(),
                resign_level: None,
                match_bots: None,
                cubeless: false,
            };
            snapshot = table.step(&request).await?;
        }
        bail!("{name} did not yield within the bounded action chain")
    })
    .await
    .with_context(|| {
        format!("{name} play action timed out, including the wait for engine access")
    })?
}

/// Restore a reference position, choose and apply exactly one checker turn.
pub(super) async fn benchmark_checker_turn(
    bot: &ExternalBot<'_>,
    previous: (&str, &str),
    bot_player: i32,
    dice: [i32; 2],
) -> Result<()> {
    crate::engine::with_shared_access(async {
        let mut request = NativeRequest {
            new: false,
            external_bot: true,
            human_vs_human: false,
            manual_dice_mode: false,
            manual_dice: None,
            accept_resignation: None,
            human_player: 1 - bot_player,
            match_length: 11,
            plies: 1,
            native_id: previous.1,
            action: "inspect",
            notation: None,
            resign_level: None,
            match_bots: None,
            cubeless: false,
        };
        let mut table = Table::restore(previous.1, 1, previous.0)?;
        let before = table.step(&request).await?;
        ensure!(
            before.player == bot_player && before.dice == dice,
            "Benchmark checkpoint differs from reference"
        );
        let notation = match bot {
            ExternalBot::NeonGammon(neongammon) => {
                neongammon::chosen_move(neongammon, &before, false, None)
                    .await?
                    .0
            }
            ExternalBot::TachiAi(tachiai, plies) => {
                choose_tachiai(tachiai, *plies, &before).await?.notation
            }
            ExternalBot::PureTd(puretd, plies) => {
                choose_puretd(puretd, *plies, &before).await?.notation
            }
        };
        request.action = if notation.is_some() { "move" } else { "pass" };
        request.notation = notation.as_deref();
        request.native_id = &before.native_id;
        let after = table.step(&request).await?;
        ensure!(
            after.history.len() == before.history.len() + 1
                && after
                    .history
                    .last()
                    .is_some_and(|turn| turn.player == bot_player && turn.dice == dice),
            "The engine did not complete exactly one checker turn"
        );

        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires a BGBlitz install; no database"]
    async fn tachiai_executes_reference_checker_turns_standalone() {
        let bot = TachiEngine::new(crate::engines::TachiSnapshot::probe(2).await.unwrap());
        for plies in [1, 4] {
            execute_reference_turns(ExternalBot::TachiAi(&bot, plies)).await;
        }
    }

    #[tokio::test]
    #[ignore = "requires PureTD assets; no database"]
    async fn puretd_executes_reference_checker_turns_standalone() {
        let bot = PureTdEngine::new(crate::engines::PureTdSnapshot::probe(2).await.unwrap());
        for plies in [1, 2, 3] {
            execute_reference_turns(ExternalBot::PureTd(&bot, plies)).await;
        }
    }

    async fn execute_reference_turns(bot: ExternalBot<'_>) {
        let turns: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../benchmarks/play_turns_v1.json")).unwrap();
        for turn in &turns {
            benchmark_checker_turn(
                &bot,
                (
                    turn["sgf"].as_str().unwrap(),
                    turn["native_id"].as_str().unwrap(),
                ),
                turn["bot_player"].as_i64().unwrap() as i32,
                serde_json::from_value(turn["dice"].clone()).unwrap(),
            )
            .await
            .unwrap();
        }
    }
}
