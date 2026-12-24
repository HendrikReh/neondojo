use super::Assessment;
use crate::{
    backgammon::ids::{Field, MatchId},
    game_plan::{self, GamePlan},
    match_analysis::{Decision, evaluated_equities},
    play::{PlayDecision, PlayHistorySnapshot, PlaySession},
    position_facts::{self, GameContextFacts, MatchContextInput},
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

#[derive(Serialize, Default)]
struct Counts {
    evaluated: usize,
    errors: usize,
    loss: f64,
    unavailable: usize,
    forced: usize,
}

#[derive(Serialize)]
struct Evidence<'a> {
    evidence_ref: String,
    game: i32,
    decision: i32,
    engine: &'a str,
    played: &'a str,
    best: &'a str,
    loss: f64,
    severity: &'static str,
    topics: Vec<&'static str>,
    context: Value,
    first_attempt: Option<Value>,
}

struct AlignedDecision<'d, 'e> {
    decision: &'d Decision,
    event: Option<&'e PlayHistorySnapshot>,
    checker_no: i32,
    no_double: bool,
}

pub(super) fn build(session: &PlaySession, sgf: &str, language: &str) -> Result<Value> {
    let review = session.review.as_ref().context("Missing report analysis")?;
    let history = crate::play::build_history_snapshots(session, sgf)?;
    let attempts = index_first_attempts(session);
    let mut evidence = Vec::new();
    let mut category: BTreeMap<&str, Counts> = BTreeMap::new();
    let mut human_count = 0;
    let mut context_missing = 0;
    for game in &review.games {
        for aligned in align_game_decisions(game.game_no, &game.decisions, &history.items) {
            let decision = aligned.decision;
            if decision.player != session.human_player {
                continue;
            }
            human_count += 1;
            let evaluated = evaluated_equities(decision).is_some();
            let severity = session
                .error_thresholds
                .classify(decision.equity_loss)
                .as_str();
            let (topics, context, first_attempt) =
                decision_context(&aligned, game.game_no, evaluated, &attempts)?;
            if context.is_null() {
                context_missing += 1;
            }
            record_category_counts(
                &mut category,
                &topics,
                decision,
                evaluated,
                session.error_thresholds.questionable,
            );
            if evaluated {
                evidence.push(Evidence {
                    evidence_ref: format!("{}:{}", game.game_no, decision.decision_no),
                    game: game.game_no,
                    decision: decision.decision_no,
                    engine: &game.engine,
                    played: &decision.played,
                    best: &decision.best,
                    loss: decision.equity_loss,
                    severity,
                    topics,
                    context,
                    first_attempt,
                });
            }
        }
    }
    ensure!(!evidence.is_empty(), "No evaluated player decisions");
    let evaluated = evidence.len();
    let selected = select_examples(evidence);
    Ok(json!({
        "output_language": language,
        "target_player": if session.human_player == 0 { "white" } else { "black" },
        "match_context": {
            "match_length": session.match_length, "final_score_white_black": session.scores,
            "play_mode": session.play_mode, "conceded": session.match_forfeited,
            "reached_games": session.game_no, "analyzed_games": review.games.len(),
        },
        "analysis": {
            "plies": review.analysis_plies, "assisted": review.assisted,
            "first_attempt_pr_on_reached_positions": review.first_attempt_rating,
            "first_attempt_pr_method": review.first_attempt_rating_method,
            "independent_first_attempts": review.independent_first_attempt_count,
            "assisted_first_attempts": review.assisted_first_attempt_count,
            "native_statistics_complete": review.games.iter().all(|game| game.statistics.is_some()),
        },
        "coverage": {
            "snapshot_decisions": human_count, "evaluated_decisions": evaluated,
            "decisions_without_aligned_position": context_missing, "examples": selected.len(),
            "backgame_membership": "candidate only: two or more anchors in the opponent home board while behind in pips",
            "hit_membership": "only known when saved best and played differ in hit notation; no denominator for all hit choices",
            "opening_membership": "first three checker plies of the game",
            "board_convention": "player_on_roll_moves_24_to_1 (canonical_facts; never mirror)",
            "facts_schema_version": position_facts::FACTS_SCHEMA_VERSION,
        },
        "assessment_basis": "played choices; separately labeled recorded first attempts",
        "category_summaries": category,
        "decision_evidence": selected,
    }))
}

fn index_first_attempts(session: &PlaySession) -> BTreeMap<(i32, usize, &str), &PlayDecision> {
    session
        .decisions
        .iter()
        .filter(|decision| decision.committed && decision.original_action.is_some())
        .map(|decision| {
            (
                (
                    decision.game_no,
                    decision.history_index,
                    attempt_kind(decision),
                ),
                decision,
            )
        })
        .collect()
}

fn align_game_decisions<'d, 'e>(
    game_no: i32,
    decisions: &'d [Decision],
    history: &'e [PlayHistorySnapshot],
) -> Vec<AlignedDecision<'d, 'e>> {
    let events: Vec<_> = history
        .iter()
        .filter(|event| event.game_no == game_no && event.kind != "resign")
        .collect();
    let (mut event_index, mut checker_no, mut aligned) = (0, 0, true);
    let mut rows = Vec::with_capacity(decisions.len());
    for (index, decision) in decisions.iter().enumerate() {
        let no_double = decision.kind == "cube" && decision.played == "no double";
        if decision.kind == "checker" {
            checker_no += 1;
        }
        let event = events.get(event_index).copied().filter(|event| {
            let before = &event.before;
            let dice_match = decision.dice.is_some_and(|dice| {
                before.dice.as_slice() == dice || before.dice.as_slice() == [dice[1], dice[0]]
            });
            aligned
                && decision.decision_no == index as i32 + 1
                && before.player == decision.player
                && match decision.kind.as_str() {
                    "checker" => {
                        event.kind == "checker"
                            && decision.checker_no == Some(checker_no)
                            && dice_match
                    }
                    "cube" if no_double => {
                        event.kind == "checker" && decision.checker_no == Some(checker_no + 1)
                    }
                    "cube" => {
                        event.kind == "cube"
                            && before.notation.eq_ignore_ascii_case(&decision.played)
                    }
                    _ => false,
                }
        });
        aligned &= event.is_some();
        if !no_double {
            event_index += 1;
        }
        rows.push(AlignedDecision {
            decision,
            event,
            checker_no,
            no_double,
        });
    }
    rows
}

fn decision_context<'a>(
    aligned: &AlignedDecision<'a, '_>,
    game_no: i32,
    evaluated: bool,
    attempts: &BTreeMap<(i32, usize, &'a str), &'a PlayDecision>,
) -> Result<(Vec<&'static str>, Value, Option<Value>)> {
    let decision = aligned.decision;
    let mut topics = vec![if decision.kind == "checker" {
        "checker"
    } else {
        "cube"
    }];
    let Some(event) = aligned.event else {
        return Ok((topics, Value::Null, None));
    };
    let position = &event.before;
    let (Ok(board), Some(match_id)) = (
        <&[i32; 26]>::try_from(position.board.as_slice()),
        MatchId::decode(&position.gnubg_match_id),
    ) else {
        return Ok((topics, Value::Null, None));
    };
    let plans = game_plan::classify(board).map_err(anyhow::Error::msg)?;
    let (plan, opponent_plan) = if decision.player == 0 {
        (plans.white, plans.black)
    } else {
        (plans.black, plans.white)
    };
    if matches!(plan, GamePlan::PureRace | GamePlan::Racing) {
        topics.push("race");
    }
    let contact = plan != GamePlan::PureRace;
    let (pips, _) = game_plan::absolute_pip_counts(board);
    let player_backgame = backgame_candidate(board, pips, decision.player);
    let opponent_backgame = backgame_candidate(board, pips, 1 - decision.player);
    if contact && (player_backgame || opponent_backgame) {
        topics.push("backgame");
    }
    if contact {
        topics.push("contact");
    }
    if plan == GamePlan::Priming {
        topics.push("prime");
    }
    if plan == GamePlan::Anchoring {
        topics.push("anchor");
    }
    let home = if decision.player == 0 {
        board[7..].iter().all(|n| *n <= 0)
    } else {
        board[..19].iter().all(|n| *n >= 0)
    };
    if decision.kind == "checker" {
        if aligned.checker_no <= 3 {
            topics.push("opening");
        }
        if home {
            topics.push("bear_off");
        }
        // The saved native recommendation and actual play provide both
        // sides of the comparison only when their hit markings differ.
        if evaluated && hits(&decision.best) != hits(&decision.played) {
            topics.push("hit");
        }
    }
    let owner_raw = match_id.get(Field::CUBE_OWNER);
    let owner = match owner_raw {
        0 => "white",
        1 => "black",
        _ => "centered",
    };
    let cube_owner_relative = match owner_raw {
        0 if decision.player == 0 => 1,
        1 if decision.player == 1 => 1,
        0 | 1 => -1,
        _ => 0,
    };
    let cube = 1 << match_id.get(Field::CUBE_LOG2);
    let match_length = match_id.get(Field::LENGTH);
    let scores = [match_id.get(Field::SCORE_0), match_id.get(Field::SCORE_1)];
    let (away_player, away_opponent) = if match_length > 0 {
        let p_idx = usize::try_from(decision.player).unwrap_or(0);
        (
            Some((match_length - scores[p_idx]).max(0)),
            Some((match_length - scores[1 - p_idx]).max(0)),
        )
    } else {
        (None, None)
    };
    let crawford = match_id.get(Field::CRAWFORD) == 1;
    let checker_dice = decision.dice.filter(|_| decision.kind == "checker");
    let mut labeled_moves: Vec<(&str, &str)> = Vec::new();
    if decision.kind == "checker" {
        if !decision.best.trim().is_empty() {
            labeled_moves.push(("best", &decision.best));
        }
        if !decision.played.trim().is_empty() && decision.played != decision.best {
            labeled_moves.push(("played", &decision.played));
        }
    }
    let canonical_facts = position_facts::build_from_absolute(
        board,
        decision.player,
        checker_dice,
        MatchContextInput {
            match_length,
            away_player,
            away_opponent,
            crawford,
            cube_value: cube,
            cube_owner_relative,
        },
        Some(GameContextFacts {
            game_no: Some(game_no),
            decision_no: Some(decision.decision_no),
            checker_no: decision.checker_no,
            previous_cube_action: None,
        }),
        &labeled_moves,
    )?;
    let response = matches!(decision.played.as_str(), "take" | "drop");
    let context = json!({
        "score_white_black": scores,
        "crawford": crawford,
        "cube_value_before_offer": cube, "cube_owner": owner,
        "offered_cube": response.then_some(cube * 2),
        "dice": checker_dice,
        "canonical_facts": canonical_facts,
        "game_plan": plan, "opponent_plan": opponent_plan, "contact": contact,
        "can_bear_off": home, "checker_no": decision.checker_no,
        "player_backgame_candidate": contact && player_backgame,
        "opponent_backgame_candidate": contact && opponent_backgame,
        "played_hits": (decision.kind == "checker").then(|| hits(&decision.played)),
        "best_hits": (decision.kind == "checker").then(|| hits(&decision.best)),
    });
    let kind = if decision.kind == "checker" {
        "checker"
    } else if aligned.no_double {
        "no_double"
    } else {
        &decision.played
    };
    let first_attempt = attempts
        .get(&(game_no, event.index, kind))
        .filter(|attempt| attempt.first_loss.is_some())
        .map(|attempt| {
            json!({
                "action": attempt.original_notation.as_deref()
                    .filter(|text| !text.is_empty()).or(attempt.original_action.as_deref()),
                "loss": attempt.first_loss,
                "assisted": attempt.attempts.first().map_or(attempt.assisted, |a| a.assisted),
                "retries": attempt.retry_count,
            })
        });
    Ok((topics, context, first_attempt))
}

fn record_category_counts(
    category: &mut BTreeMap<&'static str, Counts>,
    topics: &[&'static str],
    decision: &Decision,
    evaluated: bool,
    questionable: f64,
) {
    for topic in topics {
        let counts = category.entry(topic).or_default();
        if evaluated {
            counts.evaluated += 1;
            counts.loss += decision.equity_loss;
            counts.errors += usize::from(decision.equity_loss >= questionable);
        } else if decision.evaluation_status == "forced" {
            counts.forced += 1;
        } else {
            counts.unavailable += 1;
        }
    }
}

fn select_examples<'a>(mut evidence: Vec<Evidence<'a>>) -> Vec<Evidence<'a>> {
    evidence.sort_by(|a, b| {
        priority(b)
            .total_cmp(&priority(a))
            .then_with(|| a.game.cmp(&b.game))
            .then_with(|| a.decision.cmp(&b.decision))
    });
    let mut chosen = HashSet::new();
    for topic in [
        "cube", "checker", "opening", "bear_off", "hit", "backgame", "race", "prime", "contact",
        "anchor",
    ] {
        if let Some((index, _)) = evidence
            .iter()
            .enumerate()
            .find(|(_, item)| item.topics.contains(&topic))
        {
            chosen.insert(index);
        }
    }
    for topic in ["cube", "checker"] {
        if let Some((index, _)) = evidence
            .iter()
            .enumerate()
            .find(|(_, item)| item.topics.contains(&topic) && priority(item) == 0.0)
        {
            chosen.insert(index);
        }
    }
    for index in 0..evidence.len() {
        if chosen.len() >= 24 {
            break;
        }
        chosen.insert(index);
    }
    evidence
        .into_iter()
        .enumerate()
        .filter_map(|(index, item)| chosen.contains(&index).then_some(item))
        .collect()
}

// A skipped cube offer can share a history index with the following checker play.
fn attempt_kind(attempt: &PlayDecision) -> &str {
    match attempt.action.as_deref().unwrap_or("") {
        "move" | "pass" => "checker",
        "roll" | "no_double" => "no_double",
        action => action,
    }
}

fn backgame_candidate(board: &[i32; 26], pips: [i32; 2], player: i32) -> bool {
    let behind = if player == 0 {
        pips[0] > pips[1]
    } else {
        pips[1] > pips[0]
    };
    let anchors = if player == 0 {
        board[19..25].iter().filter(|&&n| n >= 2).count()
    } else {
        board[1..7].iter().filter(|&&n| n <= -2).count()
    };
    behind && anchors >= 2
}

fn hits(notation: &str) -> bool {
    notation.contains('*')
}

fn priority(item: &Evidence<'_>) -> f64 {
    item.loss.max(
        item.first_attempt
            .as_ref()
            .and_then(|a| a["loss"].as_f64())
            .unwrap_or(0.0),
    )
}

/// The report as it is saved, or `None` if it breaks a rule. A topic loses its
/// references to examples that are not tagged with it: models cite positions
/// that fit the topic but lack its tag, which is no reason to drop the report.
pub(super) fn accept(mut report: Assessment, input: &Value) -> Option<Assessment> {
    let evidence = input["decision_evidence"].as_array()?;
    if !valid(&report, evidence) {
        return None;
    }
    for item in &mut report.topics {
        let topic = serde_json::to_value(item.topic).ok()?;
        item.evidence_refs.retain(|reference| {
            evidence.iter().any(|entry| {
                entry["evidence_ref"].as_str() == Some(reference.as_str())
                    && entry["topics"]
                        .as_array()
                        .is_some_and(|topics| topics.contains(&topic))
            })
        });
    }
    Some(report)
}

fn valid(report: &Assessment, evidence: &[Value]) -> bool {
    let valid_ref = |reference: &String| {
        evidence
            .iter()
            .any(|entry| entry["evidence_ref"].as_str() == Some(reference.as_str()))
    };
    let text = |value: &str| !value.trim().is_empty() && value.len() <= 4_000;
    let unique: HashSet<_> = report.topics.iter().map(|topic| topic.topic).collect();
    let unique_decisions: HashSet<_> = report
        .key_decisions
        .iter()
        .map(|item| &item.evidence_ref)
        .collect();
    text(&report.summary)
        && text(&report.next_match_focus)
        && report.topics.len() == 10
        && unique.len() == 10
        && report.topics.iter().all(|item| {
            text(&item.observation)
                && item.evidence_refs.len() <= 3
                && item.evidence_refs.iter().all(valid_ref)
        })
        && report.key_decisions.len() <= 3
        && unique_decisions.len() == report.key_decisions.len()
        && report.key_decisions.iter().all(|item| {
            valid_ref(&item.evidence_ref) && text(&item.explanation) && text(&item.next_question)
        })
        && report.training.len() <= 3
        && report.training.iter().all(|item| {
            text(&item.focus)
                && text(&item.exercise)
                && text(&item.success_criterion)
                && !item.evidence_refs.is_empty()
                && item.evidence_refs.len() <= 3
                && item.evidence_refs.iter().all(valid_ref)
        })
        && report.limitations.len() <= 5
        && report.limitations.iter().all(|value| text(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{match_analysis::decision, match_assessment::TopicName, play::PlaySession};

    #[test]
    fn a_topic_loses_only_its_references_to_examples_of_other_topics() {
        let input = json!({ "decision_evidence": [
            { "evidence_ref": "3:43", "topics": ["checker", "prime"] },
            { "evidence_ref": "3:35", "topics": ["checker", "anchor"] },
        ]});
        // Every topic cites `refs`, and so do the key decision and the exercise.
        let report = |refs: &[&str]| -> Assessment {
            let topics: Vec<_> = TopicName::ALL
                .into_iter()
                .map(
                    |topic| json!({ "topic": topic, "observation": "text", "evidence_refs": refs }),
                )
                .collect();
            serde_json::from_value(json!({
                "summary": "text", "next_match_focus": "text", "topics": topics,
                "key_decisions": [
                    { "evidence_ref": refs[0], "explanation": "text", "next_question": "text" }
                ],
                "training": [{ "focus": "text", "exercise": "text",
                    "success_criterion": "text", "evidence_refs": refs }],
                "limitations": [],
            }))
            .unwrap()
        };

        let accepted = accept(report(&["3:35", "3:43"]), &input).unwrap();
        for item in &accepted.topics {
            let expected: &[&str] = match item.topic {
                TopicName::Checker => &["3:35", "3:43"],
                TopicName::Anchor => &["3:35"],
                TopicName::Prime => &["3:43"],
                _ => &[],
            };
            assert_eq!(item.evidence_refs, expected, "{:?}", item.topic);
            assert_eq!(item.observation, "text");
        }
        assert_eq!(accepted.key_decisions[0].evidence_ref, "3:35");
        assert_eq!(accepted.training[0].evidence_refs, ["3:35", "3:43"]);

        // An invented example still costs the report, in a topic alone too.
        assert!(accept(report(&["9:99"]), &input).is_none());
        let mut invented = report(&["3:35"]);
        invented.topics[0].evidence_refs = vec!["9:99".into()];
        assert!(accept(invented, &input).is_none());
    }

    #[test]
    fn skipped_double_keeps_pre_roll_context_and_does_not_take_a_checker_attempt() {
        // An initial W move is followed by B's cube opportunity and checker move.
        let sgf = "(;GM[6]MI[length:7][game:0][ws:0][bs:0];W[31hefe];B[51lqqr])";
        let mut opening = decision(0, "checker", "8/5 6/5", "8/5 6/5", Some((0.1, 0.1)));
        opening.decision_no = 1;
        opening.checker_no = Some(1);
        opening.dice = Some([3, 1]);
        let mut cube = decision(1, "cube", "no double", "double", Some((0.1, 0.4)));
        cube.decision_no = 2;
        cube.checker_no = Some(2);
        let mut checker = decision(1, "checker", "13/8 8/7", "13/8 6/5", Some((0.1, 0.2)));
        checker.decision_no = 3;
        checker.checker_no = Some(2);
        checker.dice = Some([5, 1]);
        let id = uuid::Uuid::new_v4();
        let mut session: PlaySession = serde_json::from_value(crate::play::test_session_json(
            id,
            json!({
                "version":3, "human_player":1, "human_name":"Private player",
                "match_length":7,
                "engine":{"id":"gnubg","version":"test","plies":2},
                "phase":"match_over","scores":[7,0],"game_no":1,"winner":0,
                "match_forfeited":true,
                "history":[{"player":0,"dice":[3,1],"notation":"8/5 6/5"},
                    {"player":1,"dice":[5,1],"notation":"13/8 8/7"}],
                "decisions":[{"id":uuid::Uuid::new_v4(),"game_no":1,"history_index":1,
                    "original_action":"move","action":"move","first_loss":0.2,"loss":0.1,
                    "warning":false,"revealed":false,"assisted":false,"retry_count":1,
                    "alternatives":[],"attempts":[],"committed":true}],
                "review":{"analysis_plies":2,"assisted":true,"first_attempt_loss":0.5,
                    "final_choice_loss":0.4,"first_attempt_count":2,"retry_count":1,
                    "first_attempt_rating":null,"first_attempt_rating_decisions":0,
                    "first_attempt_rating_method":"test","first_attempt_rating_profile":"test",
                    "independent_first_attempt_count":2,"assisted_first_attempt_count":0,
                    "games":[{"engine":"test","game_no":1,"decisions":[opening,cube,checker]}]
                }
            }),
        ))
        .unwrap();
        let input = build(&session, sgf, "de").unwrap();
        assert_eq!(input["coverage"]["evaluated_decisions"], 2);
        let items = input["decision_evidence"].as_array().unwrap();
        let cube = items
            .iter()
            .find(|item| item["evidence_ref"] == "1:2")
            .unwrap();
        let checker = items
            .iter()
            .find(|item| item["evidence_ref"] == "1:3")
            .unwrap();
        assert_eq!(cube["played"], "no double");
        assert_eq!(cube["context"]["score_white_black"], json!([0, 0]));
        assert_eq!(cube["context"]["cube_value_before_offer"], 1);
        assert!(cube["context"]["dice"].is_null());
        assert!(cube["first_attempt"].is_null());
        assert_eq!(checker["context"]["dice"], json!([5, 1]));
        assert!(checker["context"]["absolute_board"].is_null());
        assert!(checker["context"]["pips_white_black"].is_null());
        assert_eq!(
            checker["context"]["canonical_facts"]["facts_schema_version"],
            position_facts::FACTS_SCHEMA_VERSION
        );
        assert_eq!(
            checker["context"]["canonical_facts"]["before"]["player_pips"],
            167
        );
        assert_eq!(
            checker["context"]["canonical_facts"]["match_context"]["away_player"],
            7
        );
        assert!(
            !checker["context"]["canonical_facts"]["move_deltas"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(checker["first_attempt"]["loss"], 0.2);
        assert!(!input.to_string().contains("Private player"));

        let mut cube_attempt = session.decisions[0].clone();
        cube_attempt.original_action = Some("double".into());
        cube_attempt.action = Some("roll".into());
        cube_attempt.first_loss = Some(0.3);
        session.decisions.insert(0, cube_attempt);
        let input = build(&session, sgf, "de").unwrap();
        let items = input["decision_evidence"].as_array().unwrap();
        assert!(
            items
                .iter()
                .any(|item| item["evidence_ref"] == "1:2" && item["first_attempt"]["loss"] == 0.3)
        );
        assert!(
            items
                .iter()
                .any(|item| item["evidence_ref"] == "1:3" && item["first_attempt"]["loss"] == 0.2)
        );
    }
}
