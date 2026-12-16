//! Match the real roll/double and take/drop bot paths to saved game analysis.
use super::*;
use crate::backgammon::ids;
use crate::import::sgf::parse_sgf_events;
use crate::match_analysis::{AnalyzedGame, requires_cube_analysis};

#[tokio::test]
#[ignore = "requires stage12-cash, pinned assets and verified uncapped Jacoby sessions on stdin"]
async fn cash_matches_saved_analysis() -> Result<()> {
    #[derive(serde::Deserialize)]
    struct Session {
        sgf: String,
        beavers: bool,
        uncapped: bool,
        // Zero-based checker turns within one input game, including a final drop.
        expected_cash_turns: Option<Vec<usize>>,
    }
    let snapshot = NeonGammonEngine::probe(1, 2).await?;
    ensure!(
        snapshot.package_version == "5.0.0+stage12.6.cash",
        "Select stage12-cash"
    );
    let bot = NeonGammonEngine::for_play(snapshot.clone())?;
    let analysis = NeonGammonEngine::new(snapshot)?;
    let (mut games, mut offers, mut replies, mut changes) = (0, 0, 0, 0);
    for line in std::io::stdin().lines() {
        let session: Session = serde_json::from_str(&line?)?;
        ensure!(
            session.uncapped && !session.beavers,
            "Invalid session rules"
        );
        let (imported, contexts, events) = parse_sgf_events(&session.sgf)?;
        ensure!(
            session.expected_cash_turns.is_none() || imported.games.len() == 1,
            "Expected turns require a single game"
        );
        for (game, ctx) in imported.games.iter().zip(&contexts) {
            ensure!(
                ctx.length == 0 && ctx.jacoby && ctx.cube_enabled,
                "Invalid game"
            );
            let analyzed = analysis.analyze_game(&session.sgf, game.game_no, 1).await?;
            let saved: AnalyzedGame = serde_json::from_slice(&serde_json::to_vec(&analyzed)?)?;
            let mut rows = saved.decisions.iter().filter(|d| d.kind == "cube");
            let mut checker = imported
                .positions
                .iter()
                .filter(|p| p.game_no == game.game_no);
            games += 1;
            let mut turns = 0;
            let mut cash_turns = Vec::new();
            for ev in events.iter().filter(|e| e.game_no == game.game_no) {
                let turn = turns;
                turns += usize::from(ev.kind == "checker");
                if ev.kind == "resign"
                    || (ev.kind == "checker"
                        && !requires_cube_analysis(checker.next().context("Missing checker")?)?)
                {
                    continue;
                }
                let response = matches!(ev.notation.as_str(), "Take" | "Drop");
                let mid = ids::hide_dice(&ev.match_id).context("Invalid source")?;
                let state = NativeSnapshot {
                    native_id: format!("{}:{mid}", ev.position_id),
                    board: ev.board.clone(),
                    player: ev.player,
                    dice: vec![],
                    phase: if response {
                        PlayPhase::DoubleResponse
                    } else {
                        PlayPhase::Roll
                    },
                    can_double: !response,
                    legal_moves: vec![],
                    history: vec![],
                    scores: ctx.scores,
                    game_no: game.game_no,
                    winner: None,
                    opening: None,
                    resignation_declined: false,
                    match_rolls: vec![],
                    bot_costs: None,
                };
                let played = choose(&bot, &state, false, None).await?;
                let d = rows.next().context("Missing analysis")?;
                let recommended = if played.action == "roll" {
                    "no double"
                } else {
                    played.action
                };
                ensure!(
                    d.player == ev.player && d.best == recommended,
                    "Bot and analysis disagree"
                );
                let e = d.cube_evaluation.as_ref().context("Missing cube details")?;
                if let Some(cash) = e.jacoby_cash {
                    let live = analysis.cube(&ev.position_id, &mid).await?;
                    ensure!(
                        live.should_double(),
                        "Live analysis did not recommend double"
                    );
                    let feedback = cube_feedback(&state.phase, live)?;
                    ensure!(
                        feedback.len() == 2
                            && feedback[0].action == "double"
                            && feedback[0].jacoby_cash.is_some()
                            && feedback[1].action == "roll"
                            && feedback.iter().all(|a| a.loss == 0.),
                        "Inconsistent play feedback"
                    );
                    cash_turns.push(turn);
                    ensure!(
                        !response
                            && d.best == "double"
                            && d.equity_loss == 0.
                            && e.no_double == 1.
                            && e.double_pass == 1.
                            && cash.raw_no_double >= 1.
                            && cash.double_take == e.double_take
                            && e.double_take > 1.,
                        "Unexpected cash record"
                    );
                    changes += 1;
                }
                if response {
                    replies += 1;
                } else {
                    offers += 1;
                }
            }
            ensure!(
                checker.next().is_none() && rows.next().is_none(),
                "Extra analysis"
            );
            if let Some(expected) = &session.expected_cash_turns {
                ensure!(&cash_turns == expected, "Unexpected corrected turns");
            }
        }
    }
    ensure!(games > 0 && offers > 0, "No recorded offers");
    println!(
        "{}",
        serde_json::json!({"games":games,"offers":offers,"responses":replies,"cash":changes})
    );
    Ok(())
}
