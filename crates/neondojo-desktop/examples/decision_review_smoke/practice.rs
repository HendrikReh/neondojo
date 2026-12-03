use anyhow::{Context as _, Result, ensure};
use gpui_kit::{
    App, Window,
    test::{TestQueryExt, TestWindowExt},
};
use neondojo::{
    backgammon::{checker_paths, checker_turn_from_path},
    decision_library::{DecisionLibrary, ImportedPracticeQuestion, ReviewKind},
    model::Position,
    practice::evaluation::{
        CubeOfferAction, CubeResponseAction, PracticeAnswer, PracticeEvaluation,
        PracticeProvenanceKind,
    },
    recurring_mistakes::{MistakeAttemptRequest, MistakeReference},
};
use neondojo_board::{MovePreview, project_move};
use neondojo_desktop::workspaces::positions::practice_board::CheckerPracticeDraft;
use neondojo_i18n::{Locale, format_decimal, format_equity, localize_decision};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Deserialize)]
struct NativeQuestion {
    reference: MistakeReference,
    kind: String,
    position: Position,
    players: [String; 2],
}

#[derive(Serialize, Deserialize)]
pub(super) struct Case {
    player: String,
    filter: String,
    skip: usize,
    kind: String,
    moves: Vec<String>,
    feedback: Option<String>,
}

struct Sample {
    player: String,
    skip: usize,
    question: ImportedPracticeQuestion,
}

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../backend/tests/fixtures/WC2014.xg")
}

fn checker_moves(
    absolute_steps: &[(i32, i32)],
    position: &Position,
    swap: bool,
) -> Option<Vec<String>> {
    let mut draft = CheckerPracticeDraft::from_position(position);
    let mut labels = Vec::new();
    if swap {
        if !draft.swap_dice(false) {
            return None;
        }
        labels.push("Swap dice order".into());
    }
    let point_name = |point| match point {
        0 | 25 => "Bar".into(),
        -1 | 26 => "off".into(),
        point if position.player == 0 => format!("{point}"),
        point => format!("{}", 25 - point),
    };
    for &(from, to) in absolute_steps {
        if !draft.click_point(from, false)
            || !draft
                .play_steps()
                .last()
                .is_some_and(|s| (s.from, s.to) == (from, to))
        {
            return None;
        }
        labels.push(format!(
            "Move from {} to {}",
            point_name(from),
            point_name(to)
        ));
    }
    draft.can_submit().then_some(labels)
}

fn checker_answer(
    question: &ImportedPracticeQuestion,
    covered: bool,
) -> Result<Option<(PracticeAnswer, Vec<String>)>> {
    let position = &question.position;
    let bp = neondojo_desktop::review::position_to_board_position_with_options(position, true);
    let MovePreview::Ok { board: best, .. } =
        project_move(&bp.board, bp.player, &bp.dice, &question.original.best)
    else {
        anyhow::bail!("Imported best move is unavailable")
    };
    let paths = checker_paths(
        &bp.board,
        position.player,
        position.dice.as_slice().try_into()?,
    )?;
    for path in paths {
        if covered != (path.board == best) {
            continue;
        }
        let absolutes = checker_turn_from_path(&path, position.player).steps;
        let Some(moves) = [false, true]
            .into_iter()
            .find_map(|swap| checker_moves(&absolutes, position, swap))
        else {
            continue;
        };
        let answer = PracticeAnswer::Checker {
            steps: absolutes
                .into_iter()
                .map(|(from, to)| neondojo::play::PlayStep { from, to })
                .collect(),
        };
        if question.check(&answer)?.is_some() == covered {
            return Ok(Some((answer, moves)));
        }
    }
    Ok(None)
}

fn feedback_label(evaluation: &PracticeEvaluation) -> String {
    let locale = Locale::En;
    let equity =
        |value: Option<f64>| value.map_or_else(|| "—".to_owned(), |v| format_equity(locale, v));
    format!(
        "Your move: {} ({}) · Best: {} ({}) · Normalized equity loss: {}",
        localize_decision(locale, &evaluation.chosen),
        equity(evaluation.chosen_equity),
        localize_decision(locale, &evaluation.best),
        equity(evaluation.best_equity),
        format_decimal(locale, evaluation.equity_loss, 3, 3)
    )
}

async fn sample_page(db: &DecisionLibrary, player: &str, kind: ReviewKind) -> Result<Vec<Sample>> {
    let page = db.search_errors(player.into(), Some(kind), None).await?;
    Ok(db
        .practice_page(page.items.into_iter().map(|hit| hit.row.target).collect())
        .await?
        .into_iter()
        .enumerate()
        .map(|(skip, question)| Sample {
            player: player.into(),
            skip,
            question,
        })
        .collect())
}

pub(super) fn compare(sqlite_path: PathBuf, output: PathBuf) -> Result<()> {
    tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(async {
        let sqlite = DecisionLibrary::sqlite(sqlite_path).await?;
        let pg = DecisionLibrary::postgres(&std::env::var("DATABASE_URL")?).await?;
        sqlite.import_file(fixture()).await?;
        let (pg_id, _) = pg.import_file(fixture()).await?;
        let DecisionLibrary::Postgres(core) = &pg else { unreachable!() };
        let pool = &core.state().pool;
        let facade = core.facade();
        neondojo::recurring_mistakes::refresh_match(pool, pg_id).await
            .map_err(|error| anyhow::anyhow!("PostgreSQL index refresh: {error:?}"))?;
        let mut checkers = Vec::new();
        let mut cubes = Vec::new();
        for player in ["Douglas Mayfield", "Akiko Yazawa"] {
            checkers.extend(sample_page(&sqlite, player, ReviewKind::Checker).await?);
            cubes.extend(sample_page(&sqlite, player, ReviewKind::Cube).await?);
        }
        let missed = cubes.iter().find(|s| s.question.kind == "cube_offer" && s.question.original.played == "no double").context("WC2014 missed double")?;
        let response = cubes.iter().find(|s| s.question.kind == "cube_response").context("WC2014 cube response error")?;
        let mut selected = Vec::new();
        for covered in [true, false] {
            let mut found = None;
            for sample in &checkers {
                if let Some((answer, moves)) = checker_answer(&sample.question, covered)? {
                    found = Some((sample, answer, moves, covered));
                    break;
                }
            }
            selected.push(found.context("WC2014 playable checker example")?);
        }
        selected.insert(1, (missed, PracticeAnswer::CubeOffer { action: CubeOfferAction::NoDouble }, vec![], true));
        let action = if response.question.original.played == "take" { CubeResponseAction::Take } else { CubeResponseAction::Drop };
        selected.insert(2, (response, PracticeAnswer::CubeResponse { action }, vec![], true));

        let mut cases = Vec::new();
        for (sample, answer, moves, covered) in selected {
            let q = &sample.question;
            let value: serde_json::Value = sqlx::query_scalar(
                "SELECT hit FROM decision_index WHERE match_id=$1 AND game_no=$2 AND decision_no=$3
                 AND question_kind=$4 AND hit->'reference' ? 'imported_analysis_id'",
            ).bind(pg_id).bind(q.game_no).bind(q.event).bind(q.kind).fetch_one(pool).await?;
            let native: NativeQuestion = serde_json::from_value(value)?;
            ensure!(q.position.board == native.position.board && q.position.dice == native.position.dice
                && q.position.player == native.position.player && q.position.position_id == native.position.position_id
                && q.position.gnubg_match_id == native.position.gnubg_match_id && q.position.cube_enabled == native.position.cube_enabled
                && q.position.notation == native.position.notation && q.players == native.players && q.kind == native.kind,
                "Different initial board, choices, or match context at game {} event {}", q.game_no, q.event);
            if q.kind == "checker" {
                let legal = |p: &Position| -> Result<_> {
                    Ok(checker_paths(p.board.as_slice().try_into()?, p.player, p.dice.as_slice().try_into()?)?
                        .iter().map(|path| checker_turn_from_path(path, p.player)).collect::<Vec<_>>())
                };
                ensure!(legal(&q.position)? == legal(&native.position)?, "Legal checker choices differ");
            }
            let evaluation = q.check(&answer)?;
            let feedback = if covered {
                let evaluation = evaluation.context("Covered XG answer")?;
                let native = facade.attempt_recurring_mistake(MistakeAttemptRequest { reference: native.reference, answer: answer.clone() }).await?;
                ensure!(matches!(native.evaluation.provenance.kind, PracticeProvenanceKind::Stored), "Native comparison must use the imported record");
                ensure!(serde_json::to_value(&evaluation)? == serde_json::to_value(&native.evaluation)?,
                    "Feedback differs for {}: {evaluation:?}, {:?}", q.kind, native.evaluation);
                ensure!(serde_json::to_value(&q.original)? == serde_json::to_value(&native.original)?, "Original imported decision differs");
                println!("{}", serde_json::json!({"kind":q.kind,"game":q.game_no,"event":q.event,
                    "position_id":q.position.position_id,"match_id":q.position.gnubg_match_id,
                    "feedback":evaluation,"original":q.original}));
                Some(feedback_label(&evaluation))
            } else {
                ensure!(evaluation.is_none(), "Uncovered legal move was scored");
                println!("{}", serde_json::json!({"kind":q.kind,"game":q.game_no,"event":q.event,"feedback":"Not evaluated"}));
                None
            };
            let filter = if q.kind == "checker" { "errors-kind-checker" } else { "errors-kind-cube" };
            cases.push(Case { player: sample.player.clone(), filter: filter.into(), skip: sample.skip, kind: q.kind.into(),
                moves: if moves.is_empty() {
                    vec![match answer { PracticeAnswer::CubeOffer { .. } => "ds-prac-no-double",
                        PracticeAnswer::CubeResponse { action: CubeResponseAction::Take } => "ds-prac-take",
                        PracticeAnswer::CubeResponse { action: CubeResponseAction::Drop } => "ds-prac-drop",
                        PracticeAnswer::Checker { .. } => unreachable!() }.into()]
                } else { moves }, feedback });
        }
        std::fs::write(output, serde_json::to_vec(&cases)?)?;
        Ok(())
    })
}

/// Read history in a fresh process after the GPUI has finished all four cases.
pub(super) fn compare_history(path: PathBuf) -> Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let sqlite = DecisionLibrary::sqlite(path).await?;
            let pg = DecisionLibrary::postgres(&std::env::var("DATABASE_URL")?).await?;
            let DecisionLibrary::Postgres(core) = &pg else {
                unreachable!()
            };
            // The checks run in separate processes and can straddle midnight.
            // SQLite tests verify local day assignment separately.
            let expected: Vec<(String, i64, i64, f64)> = sqlx::query_as(
                "SELECT player,count(*),count(*) FILTER (WHERE verdict='best'),
                        avg(equity_loss)::double precision
                 FROM mistake_practice_attempts GROUP BY player",
            )
            .fetch_all(&core.state().pool)
            .await?;
            let actual = sqlite.practice_history().await?;
            let mut by_player = BTreeMap::<_, (i64, i64, f64)>::new();
            for day in &actual {
                let (attempts, best, loss) = by_player.entry(day.player.as_str()).or_default();
                *attempts += day.attempts;
                *best += day.best;
                *loss += day.average_equity_loss * day.attempts as f64;
            }
            ensure!(
                expected.iter().map(|row| row.1).sum::<i64>() == 3,
                "Expected three PostgreSQL checks"
            );
            ensure!(
                by_player.len() == expected.len(),
                "Different history player counts"
            );
            for (player, attempts, best, mean) in expected {
                let &(count, correct, total_loss) = by_player
                    .get(player.as_str())
                    .with_context(|| format!("SQLite history for {player}"))?;
                ensure!(
                    (count, correct) == (attempts, best)
                        && (total_loss / count as f64 - mean).abs() < 1e-12,
                    "History differs for {player}: SQLite {:?} vs PostgreSQL {:?}",
                    (count, correct, total_loss / count as f64),
                    (attempts, best, mean)
                );
            }
            println!(
                "{}",
                serde_json::json!({"verified_practice_history": actual})
            );
            Ok(())
        })
}

#[derive(Default)]
pub(super) struct NativeRound {
    case: usize,
    skipped: usize,
    movement: usize,
    first_row: Option<String>,
}

impl NativeRound {
    pub(super) fn advance(
        &mut self,
        cases: &[Case],
        expect_history: bool,
        stage: &mut u8,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let enabled = |id| {
            window
                .try_find(id)
                .is_some_and(|e| e.disabled() != Some(true))
        };
        if self.case == cases.len() {
            if *stage == 11 && enabled("errors-practice-history") {
                window.click("errors-practice-history", cx);
                *stage = 12;
            } else if *stage == 12 && window.try_find("practice-history-row-0").is_some() {
                let row = window.find("practice-history-row-0");
                assert!(row.visible());
                assert!(
                    row.label()
                        .is_some_and(|label| { label.contains(" · Douglas Mayfield · ") }),
                    "Unexpected daily history: {:?}",
                    row.label()
                );
                window.click("practice-history-close", cx);
                *stage = 13;
            } else if *stage == 13 && window.try_find("practice-history-row-0").is_none() {
                assert_eq!(
                    window.find("error-row-0").label(),
                    self.first_row.as_deref()
                );
                return true;
            }
            return false;
        }
        let case = &cases[self.case];
        match *stage {
            0 if enabled("review-error-search") => window.click("review-error-search", cx),
            1 if enabled("errors-search") => {
                let input = window
                    .elements()
                    .into_iter()
                    .find(|e| e.label() == Some("Player name") && e.value().is_some())
                    .expect("Player input");
                window.click(input.path().last().expect("Player field ID").clone(), cx);
                window.press("cmd-a", cx);
                window.press("backspace", cx);
                window.input(&case.player, cx);
                window.click(case.filter.clone(), cx);
            }
            2 if enabled("errors-practice-results") => {
                self.first_row = window.find("error-row-0").label().map(str::to_owned);
                window.click("errors-practice-results", cx);
            }
            3 if enabled("ds-prac-reveal") => {
                if self.skipped < case.skip {
                    window.click("ds-prac-reveal", cx);
                    *stage = 4;
                    return false;
                }
                assert!(window.try_find("ds-prac-attempt-feedback").is_none());
                assert!(window.find("decision-practice-board").visible());
                for (id, shown) in [
                    ("ds-prac-check", case.kind == "checker"),
                    ("ds-prac-no-double", case.kind == "cube_offer"),
                    ("ds-prac-double", case.kind == "cube_offer"),
                    ("ds-prac-take", case.kind == "cube_response"),
                    ("ds-prac-drop", case.kind == "cube_response"),
                ] {
                    assert_eq!(
                        window.try_find(id).is_some(),
                        shown,
                        "Unexpected {id} for {}",
                        case.kind
                    );
                }
                *stage = 5;
                return false;
            }
            4 if enabled("ds-prac-next") => {
                window.click("ds-prac-next", cx);
                self.skipped += 1;
                *stage = 3;
                return false;
            }
            5 if case.kind == "checker"
                && self.movement < case.moves.len()
                && enabled("board-move-chooser") =>
            {
                window.click("board-move-chooser", cx);
                *stage = 6;
                return false;
            }
            5 if case.kind == "checker"
                && self.movement == case.moves.len()
                && enabled("ds-prac-check") =>
            {
                window.click("ds-prac-check", cx);
                *stage = 7;
                return false;
            }
            5 if case.kind != "checker"
                && window
                    .try_find(case.moves[0].clone())
                    .is_some_and(|e| e.disabled() != Some(true)) =>
            {
                window.click(case.moves[0].clone(), cx);
                *stage = 7;
                return false;
            }
            6 if window.try_find("popup-menu").is_some() => {
                let item = window
                    .within("popup-menu")
                    .find_by_label(&case.moves[self.movement]);
                let id = item.path().last().expect("Move menu item ID").clone();
                window.within("popup-menu").click(id, cx);
                self.movement += 1;
                *stage = 5;
                return false;
            }
            7 if enabled("ds-prac-next") => {
                if let Some(feedback) = &case.feedback {
                    assert_eq!(
                        window.find("ds-prac-attempt-feedback").label(),
                        Some(feedback.as_str())
                    );
                } else {
                    assert_eq!(
                        window.find("ds-prac-not-evaluated").label(),
                        Some("Not evaluated")
                    );
                    assert!(window.try_find("ds-prac-attempt-feedback").is_none());
                }
                window.click("ds-prac-next", cx);
            }
            8 if enabled("ds-practice-close-done") => {
                window.click("ds-practice-close-done", cx);
                *stage = 10;
                return false;
            }
            8 if enabled("ds-prac-reveal") => window.click("ds-prac-reveal", cx),
            9 if enabled("ds-prac-next") => {
                window.click("ds-prac-next", cx);
                *stage = 8;
                return false;
            }
            10 if window.try_find("decision-practice-board").is_none()
                && enabled("errors-practice-results") =>
            {
                assert_eq!(
                    window.find("error-row-0").label(),
                    self.first_row.as_deref()
                );
                assert!(
                    window
                        .elements()
                        .iter()
                        .any(|e| e.label() == Some("Player name")
                            && e.value() == Some(case.player.as_str()))
                );
                self.case += 1;
                self.skipped = 0;
                self.movement = 0;
                *stage = 1;
                if self.case == cases.len() {
                    *stage = 11;
                    return !expect_history;
                }
                return false;
            }
            _ => return false,
        }
        *stage += 1;
        false
    }
}
