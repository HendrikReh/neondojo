use super::test_support::{MISSING_GNUBG, OnLibrary};
use crate::{
    api::PositionQuery,
    domain_error::ErrorKind,
    engine::Candidate,
    game_plan::classify_for_player,
    learning::{CardKind, CardQuery, PracticeRound, RoundAdvance, RoundAnswer, TransferRequest},
    match_analysis::Decision,
    model::Position,
    play::{CheckerTurn, test_session_json},
    practice::evaluation::{PracticeAnswer, PracticeVerdict},
    settings::EngineSnapshot,
    sqlite_store::codec::{Id, Json},
    study::ReportQuery,
};
use anyhow::Result;
use rusqlite::params;
use serde_json::{Value, json};
use uuid::Uuid;

async fn imported_positions(library: &OnLibrary, game_no: i32) -> Result<(Uuid, Vec<Position>)> {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg");
    let facade = &library.facade;
    let match_id = facade.import_match_path(&source, None).await?.r#match.id;
    let page = facade
        .list_positions(PositionQuery {
            match_id: Some(match_id),
            game_no: Some(game_no),
            limit: Some(100),
            ..Default::default()
        })
        .await?;
    assert!(page.next_cursor.is_none(), "test game must fit in one page");
    Ok((match_id, page.items))
}

fn evaluated_checker(position: &Position) -> Decision {
    Decision {
        decision_no: position.ply,
        checker_no: Some(position.ply),
        player: position.player,
        kind: "checker".into(),
        played: position.notation.clone(),
        best: position.notation.clone(),
        played_equity: Some(0.1),
        best_equity: Some(0.1),
        equity_loss: 0.0,
        severity: "none".into(),
        dice: position.dice.clone().try_into().ok(),
        evaluation_status: "evaluated".into(),
        checker_candidates: vec![Candidate {
            rank: 1,
            notation: position.notation.clone(),
            path: None,
            equity: 0.1,
            probabilities: vec![],
            plies: Some(1),
        }],
        cube_evaluation: None,
    }
}

fn advance(round: &PracticeRound, marked: bool, lesson: Option<&str>) -> RoundAdvance {
    RoundAdvance {
        version: round.version,
        marked,
        diagnosis: None,
        lesson: lesson.map(str::to_owned),
    }
}

#[tokio::test]
async fn sqlite_practice_round_persists_answer_advance_and_retry_without_rating() -> Result<()> {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    let (match_id, positions) = imported_positions(&library, 1).await?;
    let position = &positions[0];
    let decision = evaluated_checker(position);
    let dice = decision.dice.unwrap();
    let board = crate::backgammon::board::validate_slice(&position.board)?;
    let played = crate::move_assessments::after_checker_play(
        *board,
        position.player,
        dice,
        &position.notation,
    )
    .unwrap();
    let path = crate::backgammon::checker_paths(board, position.player, dice)?
        .into_iter()
        .find(|path| path.board == played)
        .unwrap();
    let steps = CheckerTurn::from_path(&path, position.player).steps;
    let deck = facade.create_deck("Round fixture".into()).await?;
    let card = Uuid::new_v4();
    let payload = json!({
        "kind":"checker", "position":position, "players":["White","Black"],
        "prompt":"Find the recorded checker play", "played":position.notation,
        "source":{"kind":"analysis","match_id":match_id,"game_no":1},
        "solution":{"engine":"GNUbg","plies":1,"candidates":decision.checker_candidates,"decision":decision}
    });
    let signature = format!(
        "{}:{}:checker",
        position.position_id, position.gnubg_match_id
    );
    library
        .store()
        .write(move |tx| -> Result<()> {
            tx.execute(
            "INSERT INTO learning_cards (id, signature, payload, due_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, 0, 0, 0)",
            params![Id(card), signature, Json(&payload)],
        )?;
            tx.execute(
                "INSERT INTO deck_cards VALUES (?1, ?2)",
                params![Id(deck.id), Id(card)],
            )?;
            Ok(())
        })
        .await?;

    let round = facade
        .start_practice_round(CardQuery {
            deck_id: Some(deck.id),
            limit: Some(10),
            ..Default::default()
        })
        .await?;
    assert_eq!((round.pass, round.index, round.total), (1, 0, 1));
    assert_eq!(round.card.as_ref().unwrap().id, card);
    assert!(round.result.is_none());

    let request_id = Uuid::new_v4();
    let answer = || RoundAnswer {
        version: round.version,
        card_version: round.card.as_ref().unwrap().version,
        request_id,
        answer: Some(PracticeAnswer::Checker {
            steps: steps.clone(),
        }),
        confidence: Some(true),
    };
    let answered = facade
        .submit_practice_round_item(round.id, answer())
        .await?;
    assert_eq!(
        answered
            .result
            .as_ref()
            .unwrap()
            .evaluation
            .as_ref()
            .unwrap()
            .verdict,
        PracticeVerdict::Best
    );
    assert_eq!(answered.summary.correct, 1);
    let repeated = facade
        .submit_practice_round_item(round.id, answer())
        .await?;
    assert_eq!(repeated.version, answered.version);
    assert_eq!(repeated.summary.correct, 1);
    let end = facade
        .advance_practice_round(
            round.id,
            advance(&answered, true, Some("Recognize the opening play")),
        )
        .await?;
    assert!(end.card.is_none());
    assert_eq!(end.summary.retry_count, 1);

    let retry = facade.retry_practice_round(round.id, end.version).await?;
    let loaded = facade.get_practice_round(round.id).await?;
    assert_eq!(
        (loaded.version, loaded.pass, loaded.index),
        (retry.version, 2, 0)
    );
    assert_eq!(loaded.card.unwrap().id, card);
    assert!(loaded.result.is_none());
    assert_eq!(
        library
            .store()
            .read(move |db| -> Result<i64> {
                Ok(db.query_row(
                    "SELECT count(*) FROM card_reviews WHERE card_id = ?1",
                    [Id(card)],
                    |row| row.get(0),
                )?)
            })
            .await?,
        0
    );
    library.close().await;
    Ok(())
}

#[tokio::test]
async fn sqlite_transfer_round_selects_unseen_positions_and_keeps_history() -> Result<()> {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    let game_no = 9;
    let (match_id, positions) = imported_positions(&library, game_no).await?;
    let (player, plan, selected) = positions
        .iter()
        .find_map(|position| {
            let plan = classify_for_player(&position.board, position.player)?;
            let same_plan: Vec<_> = positions
                .iter()
                .filter(|candidate| {
                    candidate.player == position.player
                        && classify_for_player(&candidate.board, candidate.player) == Some(plan)
                })
                .take(2)
                .cloned()
                .collect();
            (same_plan.len() == 2).then_some((position.player, plan, same_plan))
        })
        .expect("two checker decisions from the same game plan");
    let imported = facade.get_match(match_id).await?;
    let player_name = if player == 0 {
        imported.white
    } else {
        imported.black
    };
    let job = Uuid::new_v4();
    let seen = selected[0].clone();
    let unseen = selected[1].clone();
    assert_ne!(seen.position_id, unseen.position_id);
    let moves = facade.get_move_catalog(match_id, game_no).await?.items;
    // Reconstruction aligns the saved decisions to the recorded actions in order.
    // Keep placeholder rows for earlier actions whose analysis is unavailable.
    let mut analyzed = Vec::new();
    for (index, mv) in moves.into_iter().enumerate() {
        let no = i32::try_from(index + 1)?;
        let decision = if let Some(position) =
            selected.iter().find(|pos| Some(pos.id) == mv.position_uuid)
        {
            let mut decision = evaluated_checker(position);
            decision.decision_no = no;
            serde_json::to_value(decision)?
        } else {
            json!({
                "decision_no":no, "player":mv.player, "kind":mv.kind, "played":mv.notation,
                "best":"", "equity_loss":0.0, "severity":"none", "evaluation_status":"unavailable"
            })
        };
        analyzed.push((mv.position_uuid, no, mv.player, mv.kind, decision));
        if mv.position_uuid == Some(unseen.id) {
            break;
        }
    }
    library
        .store()
        .write(move |tx| -> Result<()> {
            let snapshot = EngineSnapshot::gnubg(MISSING_GNUBG);
            tx.execute(
                "INSERT INTO jobs (id, match_uuid, kind, plies, status, engine_config,
                 engine_snapshot, created_at, updated_at, game_no, completed_games, total_games,
                 source_revision)
             SELECT ?1, id, 'match', 1, 'completed', '', ?2, 0, 0, ?3, 1, 1, source_revision
             FROM matches WHERE id = ?4",
                params![Id(job), Json(&snapshot), game_no, Id(match_id)],
            )?;
            tx.execute(
                "INSERT INTO match_analysis_games (job_id, game_no, summary) VALUES (?1, ?2, ?3)",
                params![
                    Id(job),
                    game_no,
                    Json(&json!({"completed_games":1,"total_games":1}))
                ],
            )?;
            for (position, number, player, kind, decision) in analyzed {
                tx.execute(
                    "INSERT INTO move_analyses
                     (job_id, position_uuid, game_no, decision_no, player, kind, equity_loss, data)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7)",
                    params![
                        Id(job),
                        position.map(Id),
                        game_no,
                        number,
                        player,
                        kind,
                        Json(&decision)
                    ],
                )?;
            }
            let signature = format!("{}:{}:checker", seen.position_id, seen.gnubg_match_id);
            tx.execute(
                "INSERT INTO transfer_practice_seen (signature) VALUES (?1)",
                [signature],
            )?;
            Ok(())
        })
        .await?;
    facade
        .select_displayed_analysis(match_id, Some(format!("job:{job}")))
        .await?;
    let request = || TransferRequest {
        player: player_name.clone(),
        database_id: None,
        game_plan: plan,
        kind: CardKind::Checker,
        follow_up: false,
    };
    let round = facade.start_transfer_practice(request()).await?;
    assert!(round.transfer);
    assert_eq!(round.total, 1);
    assert_eq!(
        round
            .card
            .as_ref()
            .unwrap()
            .position
            .as_ref()
            .unwrap()
            .position_id,
        unseen.position_id
    );
    assert_eq!(
        facade
            .start_transfer_practice(request())
            .await
            .unwrap_err()
            .kind,
        ErrorKind::UnprocessableEntity
    );
    let revealed = facade
        .submit_practice_round_item(
            round.id,
            RoundAnswer {
                version: round.version,
                card_version: round.card.as_ref().unwrap().version,
                request_id: Uuid::new_v4(),
                answer: None,
                confidence: None,
            },
        )
        .await?;
    let finished = facade
        .advance_practice_round(
            round.id,
            advance(&revealed, false, Some("Check the anchors")),
        )
        .await?;
    assert!(finished.card.is_none());
    let history = facade.transfer_practice_history().await?;
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].id, round.id);
    assert_eq!(history[0].scope.game_plan, plan);
    assert_eq!(
        (history[0].scored, history[0].revealed, history[0].mean_loss),
        (0, 1, None)
    );
    assert_eq!(history[0].lessons, ["Check the anchors"]);
    library.close().await;
    Ok(())
}

fn report_state(id: Uuid, length: i32, game: i32, scores: [i32; 2]) -> Value {
    test_session_json(
        id,
        json!({
            "phase": "match_over", "match_length": length, "game_no": game, "scores": scores,
            "human_player": 0, "human_name": "Study fixture",
            "engine": {"id":"gnubg","version":"fixture","plies":1},
            "review": {"analysis_plies":1,"assisted":false,"first_attempt_rating":3.0},
        }),
    )
}

#[tokio::test]
async fn sqlite_report_cursors_are_exclusive_and_keep_money_games_together() -> Result<()> {
    const POINT_A: Uuid = Uuid::from_u128(10);
    const POINT_B: Uuid = Uuid::from_u128(11);
    const MONEY: Uuid = Uuid::from_u128(12);
    const GAME_1: Uuid = Uuid::from_u128(20);
    const GAME_2: Uuid = Uuid::from_u128(21);
    const RUNNING: Uuid = Uuid::from_u128(30);
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    library.store().write(|tx| -> Result<()> {
        let mut running = report_state(RUNNING, 5, 1, [0, 0]);
        running["phase"] = json!("move");
        for (id, state) in [
            (POINT_A, report_state(POINT_A, 5, 2, [5, 2])),
            (POINT_B, report_state(POINT_B, 5, 2, [3, 5])),
            (MONEY, report_state(MONEY, 0, 2, [5, 2])),
            (RUNNING, running),
        ] {
            tx.execute(
                "INSERT INTO play_sessions (id, gnubg_path, native_id, created_at, updated_at, state, sgf)
                 VALUES (?1, '/missing/gnubg', 'fixture', 0, 1000000, ?2, '')",
                params![Id(id), Json(&state)],
            )?;
        }
        for (id, game, scores) in [(GAME_1, 1, [4, 0]), (GAME_2, 2, [5, 2])] {
            tx.execute(
                "INSERT INTO study_report_snapshots
                 (id, session_id, game_no, state, sgf, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, '', 0, 1000000)",
                params![Id(id), Id(MONEY), game, Json(&report_state(MONEY, 0, game, scores))],
            )?;
        }
        Ok(())
    }).await?;
    for (group_by, expected_pages) in [
        (
            None,
            vec![vec![GAME_2], vec![GAME_1], vec![POINT_B], vec![POINT_A]],
        ),
        (
            Some("session".into()),
            vec![vec![GAME_1, GAME_2], vec![POINT_B], vec![POINT_A]],
        ),
    ] {
        let mut after = None;
        for (index, expected) in expected_pages.iter().enumerate() {
            let page = library
                .facade
                .list_study_reports(ReportQuery {
                    limit: Some(1),
                    after,
                    group_by: group_by.clone(),
                })
                .await?;
            let ids: Vec<_> = page.items.iter().map(|item| item.id).collect();
            assert_eq!(ids, *expected, "page {index} for {group_by:?}");
            for item in page.items.iter().filter(|item| item.session_id == MONEY) {
                assert_eq!(item.session_scores, [5, 2]);
            }
            assert_eq!(page.next_cursor.is_some(), index + 1 < expected_pages.len());
            after = page.next_cursor;
        }
    }
    library.close().await;
    Ok(())
}
