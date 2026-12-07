//! Parity of recurring mistakes: the mistake groups of every player choice,
//! their unanalyzed matches, practice questions, revealed answers, attempts
//! and practice history, and the decision search, on PostgreSQL and on a
//! library transferred from it before either built its decision index.
//!
//! PostgreSQL answers once its browse-index worker has built the index; the
//! scenario runs that worker's backfill where PostgreSQL would. A library
//! rebuilds the stale entries of a scope when it reads it, so the index rows
//! both stores end with are compared too.

use super::{
    actions_tests::{rows_on_library, rows_on_postgres},
    browse_tests::{SOURCES, seed},
    catalog_tests::seed_catalog,
    parity::{self, MISSING_GNUBG, Transcript},
    review_tests::{execute, execute_both},
    statistics_tests::{self, COMPETITION, GNUBG, RESULTS, seed_statistics},
};
use crate::{
    domain_error::DomainError,
    facade::BackendFacade,
    model::Position,
    play::PlayStep,
    recurring_mistakes::{DecisionSearchSort, MistakeAnswer, MistakePracticeQuestion},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::collections::HashSet;
use uuid::Uuid;

/// Choose the analyses the recurring mistakes read: the results match's
/// first whole-match job (its stored choice was stale), the imported
/// analysis of the rollout match (whose stored choice named another match's
/// job) and of the match in an unfinished competition, which the catalog
/// leaves out until the competition ends.
///
/// Then shape the matches the groups, filters and sorts tell apart:
/// - the GNU Backgammon match was played with assistance, so it is not
///   independent;
/// - it, the competition match and the 54-point rollout share a date, so
///   only the match order splits their player's matches into halves;
/// - Douglas Mayfield also plays white in the rollout, against an opponent
///   whose name sorts against the match order;
/// - the collection-only copy has a player of its own.
pub(super) async fn seed_mistakes(pool: &PgPool) {
    for sql in [
        format!(
            "UPDATE analysis_selections SET analysis_id = 'job:{}', source_revision = 0
             WHERE match_id = (SELECT id FROM matches WHERE filename = '{RESULTS}')",
            statistics_tests::job(1)
        ),
        "DELETE FROM analysis_selections
         WHERE match_id = (SELECT id FROM matches WHERE filename = 'xg-rollout.xg')"
            .to_owned(),
        format!(
            "INSERT INTO analysis_selections (match_id, source_revision, analysis_id)
             SELECT id, source_revision, 'imported:' || id::text FROM matches
             WHERE filename = '{COMPETITION}'"
        ),
        format!("UPDATE matches SET play_assisted = true WHERE filename = '{GNUBG}'"),
        format!(
            "UPDATE matches SET played_on = DATE '2014-07-01'
             WHERE filename IN ('{GNUBG}', '{COMPETITION}', 'rollout-54.sgf')"
        ),
        format!(
            "UPDATE matches SET white = 'Douglas Mayfield',
                 black = CASE WHEN id < (SELECT id FROM matches WHERE filename = '{GNUBG}')
                     THEN 'Zoe Black' ELSE 'Aaron Black' END
             WHERE filename = 'rollout-54.sgf'"
        ),
        format!(
            "UPDATE matches SET white = '{COLLECTION_PLAYER}' WHERE id = '{}'",
            Uuid::from_u128(statistics_tests::REMOVED)
        ),
    ] {
        sqlx::query(&sql)
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
    }
}

/// Shape the orders the scenario reads. Practice attempts of an earlier day,
/// at noon UTC so that the day is the same in the server's time zone: the
/// history lists the newest day first.
async fn seed_orders(pool: &PgPool) {
    sqlx::query(
        "INSERT INTO mistake_practice_attempts
             (attempted_at, player, game_plan, mistake_kind, verdict, equity_loss)
         VALUES (TIMESTAMPTZ '2014-07-01 12:00:00+00', 'Douglas Mayfield', 'racing',
                 'checker', 'error', 0.011023),
                (TIMESTAMPTZ '2014-07-01 12:00:00+00', 'Douglas Mayfield', 'racing',
                 'checker', 'playable', 0.050024)",
    )
    .execute(pool)
    .await
    .unwrap();
    // Two matches that several players have not analyzed, created at the
    // same moment: their match ids order them.
    sqlx::query(
        "UPDATE matches SET created_at =
             (SELECT created_at FROM matches WHERE filename = 'analysis-game1.sgf')
         WHERE filename = 'WC2014.xg'",
    )
    .execute(pool)
    .await
    .unwrap();
}

/// The player of the statistics seed's collection-only copy, whom no choice
/// lists.
const COLLECTION_PLAYER: &str = "Collection Copy Player";

/// Players with mistakes whose answers the scenario reads under every filter.
const DETAILED_PLAYERS: usize = 3;

/// Questions of each practice answer that the scenario reveals and answers.
const ANSWERED_PER_PRACTICE: usize = 2;

const GAME_PLANS: [&str; 6] = [
    "opening",
    "pure_race",
    "racing",
    "attacking",
    "priming",
    "anchoring",
];

const MISTAKE_KINDS: [&str; 6] = [
    "checker",
    "missed_double",
    "premature_double",
    "wrong_take",
    "wrong_pass",
    "unclassified_cube",
];

const SORTS: [DecisionSearchSort; 9] = [
    DecisionSearchSort::Match,
    DecisionSearchSort::Move,
    DecisionSearchSort::Kind,
    DecisionSearchSort::Score,
    DecisionSearchSort::Cube,
    DecisionSearchSort::Played,
    DecisionSearchSort::Best,
    DecisionSearchSort::Loss,
    DecisionSearchSort::Source,
];

fn query<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value.clone()).unwrap_or_else(|error| panic!("{value}: {error}"))
}

/// `base` with the fields of `extra`.
fn with(base: &Value, extra: &Value) -> Value {
    let mut merged = base.clone();
    for (key, value) in extra.as_object().unwrap() {
        merged[key] = value.clone();
    }
    merged
}

async fn record<T: Serialize>(
    t: &mut Transcript,
    name: &str,
    work: impl std::future::Future<Output = Result<T, DomainError>>,
) -> Option<T> {
    t.step(name, work.await).ok()
}

/// Build PostgreSQL's decision index as its browse-index worker does. A
/// library has no worker: it rebuilds what a read needs.
pub(super) async fn index(facade: &BackendFacade) {
    let state = facade.state();
    if state.library().is_some() {
        return;
    }
    let mut after = None;
    while crate::recurring_mistakes::backfill_batch(state.reference_pool(), &mut after)
        .await
        .unwrap()
    {}
}

/// The steps of the legal play of `position` that ends as `notation` does.
pub(super) fn steps_to(position: &Position, notation: &str) -> Option<Vec<PlayStep>> {
    let target = crate::move_assessments::after_play(position, notation)?;
    let board: [i32; 26] = position.board.as_slice().try_into().ok()?;
    let dice: [i32; 2] = position.dice.as_slice().try_into().ok()?;
    let path = crate::backgammon::checker_paths(&board, position.player, dice)
        .ok()?
        .into_iter()
        .find(|path| path.board == target)?;
    Some(
        crate::backgammon::checker_turn_from_path(&path, position.player)
            .steps
            .into_iter()
            .map(|(from, to)| PlayStep { from, to })
            .collect(),
    )
}

/// Answers to `question`: the best and the played checker play, or both
/// cube actions.
fn answers(question: &MistakePracticeQuestion, revealed: &MistakeAnswer) -> Vec<(String, Value)> {
    match question.kind.as_str() {
        "checker" => [("best", &revealed.best), ("played", &revealed.played)]
            .into_iter()
            .map(|(name, notation)| {
                let steps = steps_to(&question.position, notation).unwrap_or_default();
                (
                    format!("the {name} play"),
                    json!({"kind": "checker", "steps": steps}),
                )
            })
            .collect(),
        "cube_offer" => ["no_double", "double"]
            .into_iter()
            .map(|action| {
                (
                    action.into(),
                    json!({"kind": "cube_offer", "action": action}),
                )
            })
            .collect(),
        _ => ["take", "drop"]
            .into_iter()
            .map(|action| {
                (
                    action.into(),
                    json!({"kind": "cube_response", "action": action}),
                )
            })
            .collect(),
    }
}

/// The player choices of the library.
async fn players(facade: &BackendFacade, t: &mut Transcript, label: &str) -> Vec<String> {
    record(
        t,
        &format!("{label}: players"),
        facade.list_recurring_mistakes(query(json!({}))),
    )
    .await
    .map(|answer| answer.players)
    .unwrap_or_default()
}

/// The groups of each player under `variants`; the players with a group
/// under the first one.
async fn groups(
    facade: &BackendFacade,
    t: &mut Transcript,
    label: &str,
    players: &[String],
    variants: &[(&str, Value)],
) -> Vec<(String, Vec<(Value, Value)>)> {
    let mut found = Vec::new();
    for player in players {
        for (n, (name, extra)) in variants.iter().enumerate() {
            let answer = record(
                t,
                &format!("{label}: mistakes of {player}, {name}"),
                facade.list_recurring_mistakes(query(with(&json!({"player": player}), extra))),
            )
            .await;
            if n == 0
                && let Some(answer) = answer
                && !answer.groups.is_empty()
            {
                let groups = answer
                    .groups
                    .iter()
                    .map(|group| (json!(group.game_plan), json!(group.mistake_kind)))
                    .collect();
                found.push((player.clone(), groups));
            }
        }
    }
    found
}

/// Practice of each group, then reveal and answer the first questions.
async fn practice(
    facade: &BackendFacade,
    t: &mut Transcript,
    label: &str,
    groups: &[(String, Vec<(Value, Value)>)],
) {
    for (player, groups) in groups {
        for (n, (plan, kind)) in groups.iter().enumerate() {
            let request = json!({
                "player": player, "game_plan": plan, "mistake_kind": kind, "min_loss": 0.0,
            });
            let questions = |request: Value| async {
                facade
                    .practice_recurring_mistake(query(request))
                    .await
                    .map(|mut practice| {
                        // A practice with contrasting opportunities is shuffled.
                        practice.items.sort_by_key(|q| {
                            (
                                q.reference.game_no,
                                q.reference.decision_no,
                                q.position.id,
                                q.kind.clone(),
                            )
                        });
                        practice
                    })
            };
            let name = format!("{label}: practice of {player}, {plan} {kind}");
            if n == 0 {
                let independent = with(&request, &json!({"independent_only": true}));
                let outcome = questions(independent).await;
                drop(t.step(&format!("{name}, independent"), outcome));
            }
            let outcome = questions(request).await;
            let Ok(practice) = t.step(&name, outcome) else {
                continue;
            };
            for question in practice.items.iter().take(ANSWERED_PER_PRACTICE) {
                let at = format!(
                    "{name}, game {} decision {}",
                    question.reference.game_no, question.reference.decision_no
                );
                let Some(revealed) = record(
                    t,
                    &format!("{at}: reveal"),
                    facade.reveal_recurring_mistake(&question.reference),
                )
                .await
                else {
                    continue;
                };
                for (answer_name, answer) in answers(question, &revealed) {
                    record(
                        t,
                        &format!("{at}: attempt {answer_name}"),
                        facade.attempt_recurring_mistake(query(json!({
                            "reference": question.reference, "answer": answer,
                        }))),
                    )
                    .await;
                }
            }
        }
    }
}

/// Searches of `player`: by default and of every loss, then with `filters`
/// every filter, and with `sorts` every sort in both directions.
async fn search(
    facade: &BackendFacade,
    t: &mut Transcript,
    label: &str,
    player: &str,
    events: Uuid,
    filters: bool,
    sorts: bool,
) {
    let mut variants = vec![
        ("by default", json!({})),
        ("every loss", json!({"min_loss": 0.0})),
        ("large errors", json!({"min_loss": 0.1})),
        ("small losses", json!({"min_loss": 0.0, "max_loss": 0.05})),
        ("ascending", json!({"min_loss": 0.0, "direction": "asc"})),
        ("page 2", json!({"min_loss": 0.0, "page": 2, "limit": 5})),
        (
            "past the end",
            json!({"min_loss": 0.0, "page": 50, "limit": 100}),
        ),
        ("events", json!({"min_loss": 0.0, "database_id": events})),
        ("cube 2", json!({"min_loss": 0.0, "cube_value": 2})),
    ];

    for kind in ["checker", "cube_offer", "cube_response"] {
        variants.push((kind, json!({"min_loss": 0.0, "kind": kind})));
    }
    for owner in ["self", "opponent", "centered"] {
        variants.push((owner, json!({"min_loss": 0.0, "cube_owner": owner})));
    }
    let named: Vec<(String, Value)> = variants
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .chain([1, 2, 3, 5, 7].into_iter().flat_map(|away| {
            [
                (
                    format!("{away} away"),
                    json!({"min_loss": 0.0, "away": away}),
                ),
                (
                    format!("opponent {away} away"),
                    json!({"min_loss": 0.0, "opponent_away": away}),
                ),
            ]
        }))
        .chain(
            MISTAKE_KINDS
                .iter()
                .map(|kind| (format!("{kind} errors"), json!({"mistake_kind": kind}))),
        )
        .chain(GAME_PLANS.iter().map(|plan| {
            (
                format!("{plan} decisions"),
                json!({"min_loss": 0.0, "game_plan": plan}),
            )
        }))
        .collect();
    let named = if filters { &named[..] } else { &named[..2] };
    for (name, extra) in named {
        record(
            t,
            &format!("{label}: search of {player}, {name}"),
            facade.search_decisions(query(with(&json!({"player": player}), extra))),
        )
        .await;
    }
    if sorts {
        for sort in SORTS {
            for direction in ["asc", "desc"] {
                record(
                    t,
                    &format!("{label}: search of {player} by {sort:?} {direction}"),
                    facade.search_decisions_sorted(
                        query(json!({
                            "player": player, "min_loss": 0.0, "direction": direction,
                            "limit": 25, "page": 2,
                        })),
                        sort,
                    ),
                )
                .await;
            }
        }
    }
}

/// Every refused request, with `player` where a valid name is needed.
async fn refusals(facade: &BackendFacade, t: &mut Transcript, player: &str) {
    let missing = Uuid::from_u128(0xdead);
    for (name, extra) in [
        ("a blank player", json!({"player": "   "})),
        ("a control character", json!({"player": "a\u{7}b"})),
        (
            "a negative loss",
            json!({"player": player, "min_loss": -1.0}),
        ),
        ("a huge loss", json!({"player": player, "min_loss": 1001.0})),
        (
            "a missing database",
            json!({"player": player, "database_id": missing}),
        ),
        ("an unknown player", json!({"player": "Nobody At All"})),
        (
            "an unknown name to resolve",
            json!({"resolve": "Nobody At All"}),
        ),
        ("a name to resolve", json!({"resolve": player})),
    ] {
        record(
            t,
            &format!("refused: mistakes with {name}"),
            facade.list_recurring_mistakes(query(extra)),
        )
        .await;
    }
    for (name, who, database, limit) in [
        ("limit 0", player, None, Some(0)),
        ("limit 501", player, None, Some(501)),
        ("a blank player", " ", None, None),
        ("a missing database", player, Some(missing), None),
    ] {
        record(
            t,
            &format!("refused: unanalyzed matches with {name}"),
            facade.list_unanalyzed_matches(who, database, false, limit),
        )
        .await;
    }
    for (name, extra) in [
        ("a blank player", json!({"player": ""})),
        ("a negative loss", json!({"min_loss": -0.5})),
        ("a missing database", json!({"database_id": missing})),
        ("an unknown player", json!({"player": "Nobody At All"})),
    ] {
        let request = with(
            &json!({"player": player, "game_plan": "racing", "mistake_kind": "checker"}),
            &extra,
        );
        record(
            t,
            &format!("refused: practice with {name}"),
            facade.practice_recurring_mistake(query(request)),
        )
        .await;
    }
    for (name, reference) in [
        (
            "a missing job",
            json!({"job_id": missing, "game_no": 1, "decision_no": 1}),
        ),
        (
            "a missing imported analysis",
            json!({"imported_analysis_id": missing, "game_no": 1, "decision_no": 1}),
        ),
        (
            "a missing decision",
            json!({"job_id": statistics_tests::job(1), "game_no": 1, "decision_no": 9999}),
        ),
        (
            "a position analysis",
            json!({"job_id": statistics_tests::position_job(1), "game_no": 1, "decision_no": 1}),
        ),
        ("no analysis", json!({"game_no": 1, "decision_no": 1})),
    ] {
        let reference = query(reference);
        record(
            t,
            &format!("refused: reveal of {name}"),
            facade.reveal_recurring_mistake(&reference),
        )
        .await;
        record(
            t,
            &format!("refused: attempt of {name}"),
            facade.attempt_recurring_mistake(query(json!({
                "reference": reference, "answer": {"kind": "cube_offer", "action": "double"},
            }))),
        )
        .await;
    }
    for (name, extra) in [
        ("a blank player", json!({"player": " "})),
        ("max below min", json!({"min_loss": 0.2, "max_loss": 0.1})),
        ("away 0", json!({"away": 0})),
        ("away 65", json!({"opponent_away": 65})),
        ("cube 3", json!({"cube_value": 3})),
        ("limit 0", json!({"limit": 0})),
        ("a huge limit", json!({"limit": 100_000})),
        ("page 0", json!({"page": 0})),
        ("a far page", json!({"page": 1_000_000, "limit": 100})),
        ("a missing database", json!({"database_id": missing})),
        ("an unknown player", json!({"player": "Nobody At All"})),
    ] {
        record(
            t,
            &format!("refused: search with {name}"),
            facade.search_decisions(query(with(&json!({"player": player}), &extra))),
        )
        .await;
    }
}

#[allow(clippy::too_many_lines)]
async fn scenario(facade: &BackendFacade, t: &mut Transcript, events: Uuid) {
    index(facade).await;
    let players = players(facade, t, "first").await;
    let basic = [
        ("every loss", json!({"min_loss": 0.0})),
        ("by default", json!({})),
        (
            "independent",
            json!({"min_loss": 0.0, "independent_only": true}),
        ),
    ];
    // A choice resolves whatever the case of the name it is given.
    for player in &players {
        record(
            t,
            &format!("first: resolve {player} in capitals"),
            facade.list_recurring_mistakes(query(json!({"resolve": player.to_uppercase()}))),
        )
        .await;
    }
    let with_groups = groups(facade, t, "first", &players, &basic).await;
    // Every filter, for the first players with mistakes.
    let mut variants = vec![
        ("large errors", json!({"min_loss": 0.2})),
        ("events", json!({"min_loss": 0.0, "database_id": events})),
    ];
    for plan in GAME_PLANS {
        variants.push((plan, json!({"min_loss": 0.0, "game_plan": plan})));
    }
    let detailed: Vec<String> = with_groups
        .iter()
        .take(DETAILED_PLAYERS)
        .map(|(player, _)| player.clone())
        .collect();
    groups(facade, t, "first", &detailed, &variants).await;
    for player in &players {
        for (name, database, independent, limit) in [
            ("everywhere", None, false, None),
            ("one", None, false, Some(1)),
            ("events", Some(events), false, None),
            ("independent", None, true, None),
        ] {
            record(
                t,
                &format!("unanalyzed matches of {player}, {name}"),
                facade.list_unanalyzed_matches(player, database, independent, limit),
            )
            .await;
        }
    }
    practice(
        facade,
        t,
        "first",
        &with_groups[..DETAILED_PLAYERS.min(with_groups.len())],
    )
    .await;
    record(t, "history", facade.list_mistake_practice_history()).await;
    // Practice catalogues the match without a game catalog, which leaves its
    // index entry stale until the worker runs again.
    index(facade).await;
    for (n, (player, _)) in with_groups.iter().enumerate() {
        search(
            facade,
            t,
            "first",
            player,
            events,
            n < DETAILED_PLAYERS,
            true,
        )
        .await;
    }
    let player = with_groups
        .first()
        .map_or("", |(player, _)| player.as_str());
    refusals(facade, t, player).await;
    // Changes that leave index entries stale: a failed job chosen, a deleted
    // saved decision, the competition ended, a player renamed with spaces
    // around the name, a cubeless game, and an empty imported revision.
    for sql in [
        format!(
            "UPDATE analysis_selections SET analysis_id = 'job:{}'
             WHERE match_id = (SELECT id FROM matches WHERE filename = '{RESULTS}')",
            statistics_tests::job(3)
        ),
        format!(
            "DELETE FROM play_sessions
             WHERE library_match_id = (SELECT id FROM matches WHERE filename = '{COMPETITION}')"
        ),
        format!(
            "UPDATE match_games SET cube_enabled = false
             WHERE match_uuid = (SELECT id FROM matches WHERE filename = '{GNUBG}')
                 AND game_no = 1"
        ),
        "UPDATE imported_analysis_revisions SET revision = ''
         WHERE match_id = (SELECT id FROM matches WHERE filename = 'xg-rollout.xg')"
            .to_owned(),
    ] {
        execute_both(facade, &sql).await;
    }
    // A library write runs what PostgreSQL's triggers do: a new revision for
    // the job, and forgetting the index entry of a renamed match.
    let deleted = "DELETE FROM move_analyses WHERE id = (SELECT max(id) FROM move_analyses
         WHERE job_id IN (SELECT id FROM jobs WHERE engine_config = 'f8'));";
    execute(
        facade,
        deleted,
        &format!(
            "{deleted} UPDATE native_analysis_revisions SET revision = 'tx:deleted'
             WHERE job_id IN (SELECT id FROM jobs WHERE engine_config = 'f8');"
        ),
    )
    .await;
    let renamed =
        "UPDATE matches SET white = '  Renamed Player ' WHERE filename = 'rollout-54.sgf';";
    execute(
        facade,
        renamed,
        &format!(
            "{renamed} DELETE FROM decision_index_matches
             WHERE match_id = (SELECT id FROM matches WHERE filename = 'rollout-54.sgf');"
        ),
    )
    .await;
    index(facade).await;
    let players = self::players(facade, t, "changed").await;
    // The first reads after a change rebuild what it left stale.
    for player in &players {
        record(
            t,
            &format!("changed: unanalyzed matches of {player}"),
            facade.list_unanalyzed_matches(player, None, false, None),
        )
        .await;
    }
    let with_groups = groups(
        facade,
        t,
        "changed",
        &players,
        &[
            ("every loss", json!({"min_loss": 0.0})),
            ("by default", json!({})),
            (
                "independent",
                json!({"min_loss": 0.0, "independent_only": true}),
            ),
        ],
    )
    .await;
    practice(
        facade,
        t,
        "changed",
        &with_groups[..DETAILED_PLAYERS.min(with_groups.len())],
    )
    .await;
    for (player, _) in &with_groups {
        search(facade, t, "changed", player, events, false, false).await;
    }
    record(
        t,
        "history after changes",
        facade.list_mistake_practice_history(),
    )
    .await;
    // The results match's first job chosen again; a search reads first.
    execute_both(
        facade,
        &format!(
            "UPDATE analysis_selections SET analysis_id = 'job:{}'
             WHERE match_id = (SELECT id FROM matches WHERE filename = '{RESULTS}')",
            statistics_tests::job(1)
        ),
    )
    .await;
    index(facade).await;
    for player in &players {
        search(facade, t, "restored", player, events, false, false).await;
    }
}

/// The rows this slice writes, on each store.
const TABLES: [(&str, &str, &str); 3] = [
    (
        "index entries",
        "SELECT json_build_array(match_id::text, fingerprint)::text FROM decision_index_matches",
        "SELECT json_array(nd_uuid(match_id), fingerprint) FROM decision_index_matches",
    ),
    (
        "indexed decisions",
        "SELECT json_build_array(match_id::text, seq, game_no, decision_no, player_name,
             question_kind, game_plan, opportunity, mistake_kind,
             round(equity_loss * 1000000)::bigint, match_length, away_own, away_opponent,
             cube_value, cube_owner, played_on::text, hit)::text
         FROM decision_index",
        "SELECT json_array(nd_uuid(match_id), seq, game_no, decision_no, player_name,
             question_kind, game_plan, opportunity, mistake_kind,
             CAST(round(equity_loss * 1000000) AS INTEGER), match_length, away_own,
             away_opponent, cube_value, cube_owner, played_on, json(hit))
         FROM decision_index",
    ),
    (
        "practice attempts",
        "SELECT json_build_array(player, game_plan, mistake_kind, verdict,
             round(equity_loss * 1000000)::bigint)::text
         FROM mistake_practice_attempts",
        "SELECT json_array(player, game_plan, mistake_kind, verdict,
             CAST(round(equity_loss * 1000000) AS INTEGER))
         FROM mistake_practice_attempts",
    ),
];

/// `rows` in a fixed order, with each revision token of an index entry's
/// fingerprint named `kept` when it was transferred and `new` otherwise:
/// each store writes its own tokens.
fn sorted(mut rows: Vec<Value>, before: &HashSet<String>) -> Vec<Value> {
    for row in &mut rows {
        let fields = row.as_array_mut().unwrap();
        if fields.len() == 2 {
            let fingerprint = fields[1].as_str().unwrap();
            let named: Vec<&str> = fingerprint
                .split('|')
                .map(|part| match part {
                    token if token.starts_with("tx:") && before.contains(token) => "tx:kept",
                    token if token.starts_with("tx:") => "tx:new",
                    part => part,
                })
                .collect();
            fields[1] = json!(named.join("|"));
        }
    }
    rows.sort_by_cached_key(Value::to_string);
    rows
}

/// Run the scenario on PostgreSQL and on a library transferred from it, and
/// require the same answers and rows.
async fn compare(pool: PgPool) -> (parity::OnLibrary, Transcript, String, Uuid) {
    assert_eq!(SOURCES.len(), 8);
    // SQLite groups by UTC day. Use that same day boundary for every
    // PostgreSQL connection participating in this cross-store comparison.
    let pool = sqlx::postgres::PgPoolOptions::new()
        .connect_with(
            pool.connect_options()
                .as_ref()
                .clone()
                .options([("timezone", "UTC")]),
        )
        .await
        .unwrap();
    let events = seed(&pool).await.events;
    seed_catalog(&pool).await;
    seed_statistics(&pool).await;
    seed_mistakes(&pool).await;
    seed_orders(&pool).await;
    parity::use_missing_gnubg(&pool).await;
    let before: HashSet<String> = sqlx::query_scalar(
        "SELECT revision FROM native_analysis_revisions
         UNION SELECT revision FROM imported_analysis_revisions",
    )
    .fetch_all(&pool)
    .await
    .unwrap()
    .into_iter()
    .collect();
    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;
    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    let mut expected = Transcript::default();
    Box::pin(scenario(&postgres, &mut expected, events)).await;
    for (name, sql, _) in TABLES {
        expected
            .step::<Vec<Value>>(
                name,
                Ok(sorted(rows_on_postgres(&pool, sql).await, &before)),
            )
            .unwrap();
    }
    let mut found = Transcript::default();
    Box::pin(scenario(&library.facade, &mut found, events)).await;
    for (name, _, sql) in TABLES {
        let rows = library
            .store()
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, sql)?) })
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
        found
            .step::<Vec<Value>>(name, Ok(sorted(rows, &before)))
            .unwrap();
    }
    parity::require_same(&found, &expected);
    let player = step(&found, "first: players")["ok"]["players"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap().to_owned())
        .find(|name| {
            step(&found, &format!("first: search of {name}, by default"))["ok"]["total"].as_u64()
                > Some(0)
        })
        .unwrap();
    (library, found, player, events)
}

fn step(found: &Transcript, name: &str) -> Value {
    found
        .steps()
        .iter()
        .find(|step| step["step"] == name)
        .unwrap_or_else(|| panic!("no step {name}"))["answer"]
        .clone()
}

/// The steps whose name starts with `prefix`.
fn steps<'a>(found: &'a Transcript, prefix: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
    found
        .steps()
        .iter()
        .filter(move |step| step["step"].as_str().unwrap().starts_with(prefix))
}

/// The scenario reached the cases it is there for.
fn covered(found: &Transcript) {
    let ok = |name: &str| {
        let answer = step(found, name);
        assert!(answer.get("ok").is_some(), "{name}: {answer}");
        answer["ok"].clone()
    };
    assert!(
        ok("first: players").as_object().unwrap()["players"]
            .as_array()
            .unwrap()
            .len()
            > 2
    );
    let grouped = steps(found, "first: mistakes of ")
        .filter(|step| {
            step["answer"]["ok"]["groups"]
                .as_array()
                .is_some_and(|groups| !groups.is_empty())
        })
        .count();
    assert!(grouped > 10, "{grouped} mistake answers with groups");
    let attempts: Vec<&Value> = steps(found, "first: practice of ")
        .filter(|step| step["step"].as_str().unwrap().contains(": attempt "))
        .collect();
    let verdicts: std::collections::BTreeSet<String> = attempts
        .iter()
        .filter_map(|step| step["answer"]["ok"]["evaluation"]["verdict"].as_str())
        .map(str::to_owned)
        .collect();
    assert!(verdicts.contains("best"), "{verdicts:?}");
    // Without an engine, an answer the saved analysis cannot grade is refused.
    assert!(
        attempts
            .iter()
            .any(|step| step["answer"]["error"] == "ServiceUnavailable"
                || step["answer"]["error"] == "UnprocessableEntity"),
        "no refused attempt"
    );
    let days: HashSet<String> = ok("history")["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["day"].as_str().unwrap().to_owned())
        .collect();
    assert!(days.len() > 1, "history of one day: {days:?}");
    let hits = steps(found, "first: search of ")
        .filter(|step| step["answer"]["ok"]["total"].as_u64() > Some(0))
        .count();
    assert!(hits > 20, "{hits} searches with hits");
    for refused in steps(found, "refused: ") {
        let name = refused["step"].as_str().unwrap();
        // An unknown player has no mistakes; a name resolves to a choice.
        if name.contains("resolve") || name.contains("unknown player") {
            continue;
        }
        assert!(
            refused["answer"].get("error").is_some(),
            "{name}: {}",
            refused["answer"]
        );
    }
    let mistakes =
        |phase: &str, player: &str| ok(&format!("{phase}: mistakes of {player}, every loss"));
    // The results match's first job counts; the failed job chosen later
    // does not.
    assert!(mistakes("first", "Hendrik")["analyzed_decisions"].as_u64() > Some(0));
    assert_eq!(mistakes("changed", "Hendrik")["analyzed_decisions"], 0);
    // The imported analysis of the rollout match, with cube decisions.
    assert!(mistakes("first", "XG_V1")["analyzed_decisions"].as_u64() > Some(0));
    let indexed = step(found, "indexed decisions")["ok"].clone();
    assert!(
        indexed.as_array().unwrap().iter().any(|row| {
            row[16]["source"] == "xg" && row[5].as_str().unwrap().starts_with("cube")
        }),
        "no imported cube decision"
    );
    // The match in an unfinished competition counts once it has ended.
    assert_eq!(mistakes("first", "Akiko Yazawa")["analyzed_matches"], 1);
    assert_eq!(mistakes("changed", "Akiko Yazawa")["analyzed_matches"], 2);
    // The assisted match is left out of the independent groups and practice,
    // and only the match order splits the same day's matches into halves.
    for player in ["Akiko Yazawa", "Douglas Mayfield"] {
        let independent = ok(&format!("first: mistakes of {player}, independent"));
        assert!(
            independent["analyzed_matches"].as_u64()
                < mistakes("first", player)["analyzed_matches"].as_u64(),
            "{player}: {independent}"
        );
    }
    assert!(
        steps(found, "changed: mistakes of ").any(|step| step["answer"]["ok"]["groups"]
            .as_array()
            .is_some_and(|groups| groups
                .iter()
                .any(|group| !group["rates"]["trend"].is_null()))),
        "no trend"
    );
    assert_eq!(mistakes("first", "Douglas Mayfield")["analyzed_matches"], 2);
    let listed = ok("first: players")["players"].clone();
    assert!(
        !listed
            .as_array()
            .unwrap()
            .contains(&json!(COLLECTION_PLAYER))
    );
    // The first read after a change sees it.
    assert!(
        ok("changed: unanalyzed matches of Hendrik")
            .as_array()
            .unwrap()
            .iter()
            .any(|summary| summary["filename"] == RESULTS)
    );
    assert!(ok("restored: search of Hendrik, by default")["total"].as_u64() > Some(0));
    // The renamed player is listed without the spaces around the name.
    assert!(
        ok("changed: players")["players"]
            .as_array()
            .unwrap()
            .contains(&json!("Renamed Player"))
    );
}

/// A search reads the player's decisions through `decision_index_player_loss`.
/// Of one name it reads the page in loss order without sorting; of several
/// it sorts only the keys of the covering index, and reads the page's hits.
async fn search_uses_index(library: &parity::OnLibrary, player: String, events: Uuid) {
    let plans = library
        .store()
        .read(move |db| -> crate::api::ApiResult<_> {
            let names = crate::player_scope::sqlite::names(db, &player)?;
            let several = vec![names[0].clone(), "someone else".to_owned()];
            let mut plans = Vec::new();
            for (name, request, sort, names) in [
                ("by loss", json!({}), DecisionSearchSort::Loss, &names),
                (
                    "ascending",
                    json!({"direction": "asc"}),
                    DecisionSearchSort::Loss,
                    &names,
                ),
                (
                    "filtered",
                    json!({"kind": "checker", "database_id": events}),
                    DecisionSearchSort::Loss,
                    &names,
                ),
                (
                    "several names",
                    json!({}),
                    DecisionSearchSort::Loss,
                    &several,
                ),
                ("by match", json!({}), DecisionSearchSort::Match, &names),
            ] {
                let plan = crate::recurring_mistakes::sqlite::search_plans(
                    db,
                    query(with(&json!({"player": player}), &request)),
                    sort,
                    names.clone(),
                )?;
                plans.push((name, plan));
            }
            Ok(plans)
        })
        .await
        .unwrap();
    let covering = "SEARCH d USING COVERING INDEX decision_index_player_loss";
    for (name, [count, page]) in &plans {
        assert!(
            count.iter().any(|step| step.starts_with(covering)),
            "{name}: {count:#?}"
        );
        if *name == "by match" {
            // Other orders read the hits they sort by.
            assert!(
                page.iter()
                    .any(|step| step.starts_with("SEARCH d USING INDEX decision_index_player_loss")),
                "{name}: {page:#?}"
            );
            continue;
        }
        // The page's keys come from the covering index; only the page's rows
        // are read from the table, then put back in order.
        let keys = page.iter().position(|step| step == "SCAN d");
        let keys = &page[..keys.unwrap_or_else(|| panic!("{name}: {page:#?}"))];
        assert!(
            keys.iter().any(|step| step.starts_with(covering)),
            "{name}: {page:#?}"
        );
        assert_eq!(
            keys.iter().any(|step| step.contains("TEMP B-TREE")),
            *name == "several names",
            "{name}: {page:#?}"
        );
    }
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn recurring_mistakes_match_postgres(pool: PgPool) {
    let (library, found, player, events) = compare(pool).await;
    covered(&found);
    search_uses_index(&library, player, events).await;
    library.close().await;
}
