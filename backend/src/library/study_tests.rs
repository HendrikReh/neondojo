//! Parity of card search and reviews: the card search with every filter,
//! sort and page, the card view and preview, card suggestions, the study
//! overview and queue, the daily allowance of new cards, reveals, first
//! attempts and ratings, on PostgreSQL and on a library transferred from it.
//! The answers of every call and the rows they leave behind are compared.
//!
//! The seed adds to the decks and card writes seed an Anki card with an
//! Anki review from before today, a card of a match in a running
//! competition, and an earlier review of the cubeless card.

use super::{
    actions_tests::{rows_on_library, rows_on_postgres},
    browse_tests::seed,
    cards_tests::{CUBELESS, LEGACY, seed_cards},
    mistakes_tests::steps_to,
    parity::{self, MISSING_GNUBG, Transcript},
    positions_tests::{by_name, seed_positions},
};
use crate::{
    domain_error::DomainError,
    facade::BackendFacade,
    game_plan::GamePlan,
    learning::{
        CardAttemptRequest, CardKind, CardPage, CardQuery, CardReviewState, CardTableSort,
        LearningPreferences, Rating, ReviewCard, SaveSuggestions, SuggestionQuery,
        SuggestionReference,
    },
    model::Position,
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

/// A rendered Anki card, reviewed in Anki before today.
pub(super) const ANKI: Uuid = Uuid::from_u128(0xa1);
/// A copy of a card whose match is in a running competition, in no deck.
pub(super) const BLOCKED: Uuid = Uuid::from_u128(0xb1);
pub(super) const MISSING: Uuid = Uuid::from_u128(0xdead);
/// The earlier review session of the cubeless card, expired.
const EXPIRED: Uuid = Uuid::from_u128(0x5e);
/// A deck created after the others with the largest id, holding the Anki
/// card.
const UBUNG: Uuid = Uuid::from_u128(u128::MAX);
/// A deck of the Anki card with the smallest id, whose name sorts after
/// Zeta: a card's decks list by name, not id.
const ARGER: Uuid = Uuid::from_u128(0x0dec);
/// Notes only one part of the note scope reaches: on the game of the
/// blocked card's position, on the game of cards without a position, on a
/// position of that game, on the move of the competition match the blocked
/// card's decision counts to, which is the other side's, and on the decision
/// move of a card without a position.
const NOTES: [Uuid; 5] = [
    Uuid::from_u128(0xa7e1),
    Uuid::from_u128(0xa7e2),
    // An id before the game note's: notes list by kind, then id.
    Uuid::from_u128(0xa7e0),
    Uuid::from_u128(0xa7e4),
    Uuid::from_u128(0xa7e5),
];
/// A copy of a card of a whole-match job without its position, and its
/// first attempt, whose session's day has passed.
pub(super) const POSITIONLESS: Uuid = Uuid::from_u128(0xb2);
const OLD_ATTEMPT: Uuid = Uuid::from_u128(0x5f);
/// The move `mv` of the card `c`'s decision, as the note scope finds it.
const DECISION_MOVE: &str = "mv.match_uuid = (c.payload #>> '{source,match_id}')::uuid
     AND mv.game_no = (c.payload #>> '{source,game_no}')::int
     AND mv.player = (c.payload #>> '{position,player}')::int
     AND mv.kind = CASE WHEN c.payload->>'kind' = 'checker' THEN 'checker' ELSE 'cube' END
     AND mv.move_no = (SELECT count(*) FROM move_analyses ma
         WHERE ma.job_id = (c.payload #>> '{source,job_id}')::uuid
             AND ma.game_no = (c.payload #>> '{source,game_no}')::int
             AND ma.decision_no <= (c.payload #>> '{source,decision_no}')::int
             AND ma.data->>'played' <> 'no double')";
/// The match in a running competition.
const COMPETITION: &str = "WC2014.xg";
/// The match whose native analysis replays: the suggestions read it.
const RESULTS: &str = "game-results-match.sgf";

/// Request ids: fixed, so the transcripts compare them.
pub(super) fn request(n: u128) -> Uuid {
    Uuid::from_u128(0x5e55_0000 + n)
}

/// Rows the scenario reads, found on PostgreSQL before the transfer, which
/// keeps their ids.
pub(super) struct Targets {
    /// A cube card of the rollout decks, and the answer that doubles or
    /// takes.
    pub(super) cube: (Uuid, Value),
    /// The position id and the name of the player on roll of a card of
    /// the GNU Backgammon match with notes.
    position_id: String,
    match_code: String,
    /// A card with a game note and a position note.
    two_notes: Uuid,
    player: String,
    /// A card with notes on its game, position or move.
    noted: Uuid,
    /// The match whose native analysis the suggestions read, one without a
    /// native analysis, and a collection-only copy.
    results: Uuid,
    unanalysed: Uuid,
    collection_copy: Uuid,
    /// A card of a position whose saved analysis has one best candidate,
    /// and the name of its deck.
    pub(super) position_card: Uuid,
    pub(super) position_deck: String,
}

/// Change the payload of the Rollouts checker card at `offset` in signature
/// order to `payload`, and its due time to `due`.
fn rollout_card(offset: usize, payload: &str, due: Option<&str>) -> String {
    let due = due.map_or("due_at".to_owned(), |day| {
        format!("timestamptz '{day} 08:00:00+00'")
    });
    format!(
        "UPDATE learning_cards SET payload = {payload}, due_at = {due}
         WHERE id = (SELECT c.id FROM learning_cards c
             JOIN deck_cards dc ON dc.card_id = c.id JOIN decks d ON d.id = dc.deck_id
             WHERE d.name = 'Rollouts' AND c.payload->>'kind' = 'checker'
             ORDER BY c.signature COLLATE \"C\" OFFSET {offset} LIMIT 1)"
    )
}

pub(super) async fn seed_study(pool: &PgPool) -> Targets {
    let cards = seed_cards(pool).await;
    let statements = [
        format!(
            "INSERT INTO learning_cards (id, signature, payload, tags, anki_review_count, due_at)
             VALUES ('{ANKI}', 'anki:front', '{{\"kind\": \"anki\", \"prompt\": \"Front side\"}}',
                 ARRAY['anki::deck', 'flash'], 2, timestamptz '2025-01-01 08:00:00+00')"
        ),
        format!("INSERT INTO decks (id, name) VALUES ('{UBUNG}', 'Übung')"),
        format!("INSERT INTO deck_cards (deck_id, card_id) VALUES ('{UBUNG}', '{ANKI}')"),
        format!("INSERT INTO decks (id, name) VALUES ('{ARGER}', 'Ärger')"),
        format!("INSERT INTO deck_cards (deck_id, card_id) VALUES ('{ARGER}', '{ANKI}')"),
        format!(
            "INSERT INTO deck_cards (deck_id, card_id)
             SELECT d.id, '{ANKI}' FROM decks d WHERE d.name = 'Zeta'"
        ),
        format!(
            "INSERT INTO anki_received_reviews (card_id, review_id, rating)
             VALUES ('{ANKI}', 1767225600000, 'good')"
        ),
        format!(
            "INSERT INTO learning_cards (id, signature, payload, anki_review_count, due_at)
             SELECT '{BLOCKED}', 'blocked:' || signature,
                 jsonb_set(jsonb_set(payload, '{{source,match_id}}', to_jsonb(({})::text)),
                     '{{players}}', '[\"Örjan\", \"Ünal\"]'),
                 1, timestamptz '2024-06-01 08:00:00+00'
             FROM learning_cards
             WHERE payload->>'kind' = 'checker' AND payload #>> '{{source,kind}}' = 'match'
             ORDER BY signature COLLATE \"C\" LIMIT 1",
            by_name(COMPETITION)
        ),
        format!(
            "INSERT INTO annotations (id, game_uuid, tags, comment, version)
             SELECT '{}', g.id, '{{}}', 'Gamma: ÄRGER im Spiel', 1
             FROM learning_cards c JOIN positions p ON p.id = (c.payload #>> '{{source,position_id}}')::uuid
             JOIN match_games g ON g.match_uuid = p.match_uuid AND g.game_no = p.game_no
             WHERE c.id = '{BLOCKED}'",
            NOTES[0]
        ),
        format!(
            "INSERT INTO annotations (id, game_uuid, tags, comment, version)
             SELECT '{}', g.id, ARRAY['Zulu', 'Charlie', 'alpha'], 'Delta game note', 1
             FROM match_games g WHERE g.match_uuid = {} AND g.game_no = 1",
            NOTES[1],
            by_name("xg-rollout.xg")
        ),
        format!(
            "INSERT INTO annotations (id, position_uuid, tags, comment, version)
             SELECT '{}', (c.payload #>> '{{source,position_id}}')::uuid, ARRAY['alpha'],
                 'Theta position note', 1
             FROM learning_cards c
             WHERE (c.payload #>> '{{source,match_id}}')::uuid = {}
                 AND c.payload #>> '{{source,game_no}}' = '1'
                 AND c.payload #>> '{{source,position_id}}' IS NOT NULL
             ORDER BY c.signature COLLATE \"C\" LIMIT 1",
            NOTES[2],
            by_name("xg-rollout.xg")
        ),
        format!(
            "INSERT INTO annotations (id, move_uuid, tags, comment, version)
             SELECT '{}', mv.id, '{{}}', 'Epsilon move', 1
             FROM learning_cards c JOIN match_moves mv
                 ON mv.match_uuid = (c.payload #>> '{{source,match_id}}')::uuid
                 AND mv.game_no = (c.payload #>> '{{source,game_no}}')::int
                 AND mv.move_no = (SELECT count(*) FROM move_analyses ma
                     WHERE ma.job_id = (c.payload #>> '{{source,job_id}}')::uuid
                         AND ma.game_no = (c.payload #>> '{{source,game_no}}')::int
                         AND ma.decision_no <= (c.payload #>> '{{source,decision_no}}')::int
                         AND ma.data->>'played' <> 'no double')
             WHERE c.id = '{BLOCKED}'",
            NOTES[3]
        ),
        format!(
            "INSERT INTO learning_cards (id, signature, payload)
             SELECT '{POSITIONLESS}', 'positionless:' || c.signature,
                 c.payload #- '{{source,position_id}}'
             FROM learning_cards c JOIN match_moves mv ON {DECISION_MOVE}
             WHERE c.payload #>> '{{source,kind}}' = 'match' AND c.payload->>'kind' = 'checker'
                 AND NOT EXISTS (SELECT 1 FROM annotations a WHERE a.move_uuid = mv.id)
             ORDER BY c.signature COLLATE \"C\" LIMIT 1"
        ),
        format!(
            "INSERT INTO annotations (id, move_uuid, tags, comment, version)
             SELECT '{}', mv.id, '{{}}', 'Zeta move note', 1
             FROM learning_cards c JOIN match_moves mv ON {DECISION_MOVE}
             WHERE c.id = '{POSITIONLESS}'",
            NOTES[4]
        ),
        format!(
            "INSERT INTO review_sessions (id, card_id, card_version, expires_at,
                 attempt_request_id, attempt_input, attempt_result)
             VALUES ('{OLD_ATTEMPT}', '{POSITIONLESS}', 0, timestamptz '2025-01-02 08:00:00+00',
                 '{}', '{{}}', '{{}}')",
            request(98)
        ),
        // Plans of a retired classifier, which neither filters nor counts as
        // classified.
        "INSERT INTO learning_card_game_plans (card_id, classifier, game_plan)
         SELECT id, 'retired', 'opening' FROM learning_cards"
            .to_owned(),
        // Prompts and players that sort differently trimmed, lowercased, and
        // with the players in order; a new card due before the others, and one
        // not due yet.
        rollout_card(0, "jsonb_set(payload, '{prompt}', '\"apple\"')", None),
        rollout_card(1, "jsonb_set(payload, '{prompt}', '\"Banana\"')", None),
        rollout_card(2, "jsonb_set(payload, '{prompt}', '\"   cherry\"')", None),
        rollout_card(
            3,
            "jsonb_set(jsonb_set(payload, '{prompt}', '\"\"'), '{players}', '[\"Zed\", \"Aaron\"]')",
            None,
        ),
        rollout_card(4, "payload", Some("2025-06-01")),
        rollout_card(5, "payload", Some("2100-01-01")),
        // An earlier review of the cubeless card: it was introduced before
        // today.
        format!(
            "INSERT INTO review_sessions (id, card_id, card_version, expires_at)
             VALUES ('{EXPIRED}', '{CUBELESS}', 0, timestamptz '2026-01-02 08:00:00+00')"
        ),
        format!(
            "INSERT INTO card_reviews (card_id, request_id, session_id, rating, result, reviewed_at)
             VALUES ('{CUBELESS}', '{}', '{EXPIRED}', 'good', '{{}}',
                 timestamptz '2026-01-01 08:00:00+00')",
            request(0)
        ),
    ];
    for statement in statements {
        let changed = sqlx::query(&statement)
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"))
            .rows_affected();
        assert!(changed > 0, "{statement}: no row changed");
    }
    let cube: (Uuid, String) = sqlx::query_as(
        "SELECT c.id, c.payload->>'kind' FROM learning_cards c
         JOIN deck_cards dc ON dc.card_id = c.id JOIN decks d ON d.id = dc.deck_id
         WHERE d.name = 'Rollouts' AND c.payload->>'kind' LIKE 'cube%'
         ORDER BY c.signature COLLATE \"C\" LIMIT 1",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    let action = if cube.1 == "cube_offer" {
        "double"
    } else {
        "take"
    };
    let (noted, position_id, match_code, player): (Uuid, String, String, String) =
        sqlx::query_as(&format!(
            "SELECT c.id, c.payload #>> '{{position,position_id}}',
             c.payload #>> '{{position,gnubg_match_id}}',
             c.payload -> 'players' ->> (c.payload #>> '{{position,player}}')::int
         FROM learning_cards c
         WHERE (c.payload #>> '{{source,match_id}}')::uuid = '{}'
             AND c.payload #>> '{{source,game_no}}' = '1'
             AND c.payload->>'kind' = 'checker'
         ORDER BY c.signature COLLATE \"C\" LIMIT 1",
            cards.gnubg
        ))
        .fetch_one(pool)
        .await
        .unwrap();
    let results = sqlx::query_scalar(&by_name(RESULTS))
        .fetch_one(pool)
        .await
        .unwrap();
    // A position card whose analysis has one best candidate: it becomes a
    // legal play of the card's roll, which the saved analysis grades.
    let (position_card, position_deck, position): (Uuid, String, sqlx::types::Json<Position>) =
        sqlx::query_as(
            "SELECT c.id, d.name, c.payload->'position' FROM learning_cards c
             JOIN deck_cards dc ON dc.card_id = c.id JOIN decks d ON d.id = dc.deck_id
             WHERE c.payload #>> '{solution,candidates,0,notation}' = '8/5 6/5'
                 AND c.payload->>'kind' = 'checker'
             ORDER BY c.signature COLLATE \"C\", d.name COLLATE \"C\" LIMIT 1",
        )
        .fetch_one(pool)
        .await
        .unwrap();
    let best = legal_play(&position.0);
    sqlx::query(
        "UPDATE learning_cards
         SET payload = jsonb_set(payload, '{solution,candidates,0,notation}', to_jsonb($1::text))
         WHERE id = $2",
    )
    .bind(best)
    .bind(position_card)
    .execute(pool)
    .await
    .unwrap();
    // A new card of the graded deck, due before the others, with a first
    // attempt of its earlier version.
    let earlier: Uuid = sqlx::query_scalar(
        "UPDATE learning_cards SET version = 1, due_at = timestamptz '2025-12-01 08:00:00+00'
         WHERE id = (SELECT c.id FROM learning_cards c
             JOIN deck_cards dc ON dc.card_id = c.id JOIN decks d ON d.id = dc.deck_id
             WHERE d.name = $1 AND c.id <> $2 AND c.payload->>'kind' = 'checker'
                 AND c.review_count + c.anki_review_count = 0
             ORDER BY c.signature COLLATE \"C\" LIMIT 1)
         RETURNING id",
    )
    .bind(&position_deck)
    .bind(position_card)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO review_sessions (id, card_id, card_version, expires_at,
             attempt_request_id, attempt_input, attempt_result)
         VALUES ($1, $2, 0, timestamptz '2025-12-02 08:00:00+00', $3, '{}', '{}')",
    )
    .bind(Uuid::from_u128(0x01d))
    .bind(earlier)
    .bind(request(99))
    .execute(pool)
    .await
    .unwrap();
    let unanalysed = sqlx::query_scalar(
        "SELECT m.id FROM matches m WHERE NOT m.collection_only
             AND NOT EXISTS (SELECT 1 FROM jobs j
                 WHERE j.match_uuid = m.id AND j.kind = 'match' AND j.status = 'completed')
         ORDER BY m.filename LIMIT 1",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    // The seed deletes a match and keeps its saved positions in a
    // collection-only host.
    let collection_copy = sqlx::query_scalar(
        "SELECT id FROM matches WHERE collection_only ORDER BY filename LIMIT 1",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    let two_notes = sqlx::query_scalar(
        "SELECT c.id FROM learning_cards c JOIN annotations a
             ON a.position_uuid = (c.payload #>> '{source,position_id}')::uuid
         WHERE a.id = $1 ORDER BY c.signature COLLATE \"C\" LIMIT 1",
    )
    .bind(NOTES[2])
    .fetch_one(pool)
    .await
    .unwrap();
    Targets {
        two_notes,
        unanalysed,
        collection_copy,
        position_card,
        position_deck,
        results,
        cube: (cube.0, json!({"kind": cube.1, "action": action})),
        position_id,
        match_code,
        player,
        noted,
    }
}

/// The notation of a legal play of `position`'s roll.
fn legal_play(position: &Position) -> String {
    let board: [i32; 26] = position.board.as_slice().try_into().unwrap();
    let dice: [i32; 2] = position.dice.as_slice().try_into().unwrap();
    let point = |point: usize, off: &str| match point {
        0 => off.to_owned(),
        25 => "bar".to_owned(),
        point => point.to_string(),
    };
    crate::backgammon::checker_paths(&board, position.player, dice)
        .unwrap()
        .into_iter()
        .find_map(|path| {
            let notation = path
                .steps
                .iter()
                .map(|&(from, to, _)| format!("{}/{}", point(from, "bar"), point(to, "off")))
                .collect::<Vec<_>>()
                .join(" ");
            (crate::move_assessments::after_play(position, &notation) == Some(path.board))
                .then_some(notation)
        })
        .expect("a legal play")
}

/// Replace times, which each store sets when it writes, with whether they
/// have passed. Times more than 300 days away are the seed's, and stay.
pub(super) fn blank_times(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(blank_times),
        Value::Object(fields) => {
            for (key, field) in fields.iter_mut() {
                if matches!(key.as_str(), "due_at" | "next_due_at") && !field.is_null() {
                    let time: chrono::DateTime<chrono::Utc> =
                        serde_json::from_value(field.clone()).unwrap();
                    let now = chrono::Utc::now();
                    if (time - now).num_days().abs() > 300 {
                        continue;
                    }
                    *field = json!(if time <= now { "passed" } else { "ahead" });
                } else {
                    blank_times(field);
                }
            }
        }
        _ => {}
    }
}

/// [`Transcript::step`] with times blanked.
pub(super) fn record<T: Serialize>(
    t: &mut Transcript,
    name: &str,
    outcome: Result<T, DomainError>,
) -> Result<T, DomainError> {
    match outcome {
        Ok(value) => {
            let mut json = serde_json::to_value(&value).unwrap();
            blank_times(&mut json);
            t.step::<Value>(name, Ok(json)).unwrap();
            Ok(value)
        }
        Err(error) => t.step::<T>(name, Err(error)),
    }
}

pub(super) fn query() -> CardQuery {
    CardQuery {
        limit: Some(100),
        ..CardQuery::default()
    }
}

/// Search, and require a hit.
async fn found(
    facade: &BackendFacade,
    t: &mut Transcript,
    name: &str,
    deck: Option<Uuid>,
    q: CardQuery,
) -> CardPage {
    let page = record(t, name, facade.search_cards(deck, q).await).unwrap();
    assert!(page.total > 0, "{name}: no card");
    page
}

/// Every card, page by page from a cursor.
async fn every_card(facade: &BackendFacade, t: &mut Transcript) -> Vec<Uuid> {
    let mut ids = Vec::new();
    let mut q = query();
    for page in 1.. {
        let found = record(
            t,
            &format!("every card: page {page}"),
            facade.search_cards(None, q).await,
        )
        .unwrap();
        ids.extend(found.items.iter().map(|item| item.card.id));
        let Some(after) = found.next_cursor else {
            break;
        };
        q = CardQuery {
            after: Some(after),
            ..query()
        };
    }
    assert!(ids.len() > 100, "more than one page");
    ids
}

fn preferences(new_cards_per_day: i32) -> LearningPreferences {
    LearningPreferences { new_cards_per_day }
}

async fn search(
    facade: &BackendFacade,
    t: &mut Transcript,
    ids: &Targets,
    zeta: Uuid,
    rollouts: Uuid,
) {
    let every = every_card(facade, t).await;
    record(
        t,
        "page 2 of 20",
        facade
            .search_cards(
                None,
                CardQuery {
                    page: Some(2),
                    limit: Some(20),
                    ..CardQuery::default()
                },
            )
            .await,
    )
    .unwrap();
    let refused = [
        (
            "limit 0",
            None,
            CardQuery {
                limit: Some(0),
                ..CardQuery::default()
            },
        ),
        (
            "limit 101",
            None,
            CardQuery {
                limit: Some(101),
                ..CardQuery::default()
            },
        ),
        (
            "a page and a cursor",
            None,
            CardQuery {
                page: Some(2),
                after: Some(every[0]),
                ..query()
            },
        ),
        (
            "another deck",
            Some(zeta),
            CardQuery {
                deck_id: Some(rollouts),
                ..query()
            },
        ),
        ("missing deck", Some(MISSING), query()),
        (
            "missing deck by filter",
            None,
            CardQuery {
                deck_id: Some(MISSING),
                ..query()
            },
        ),
        (
            "short position id",
            None,
            CardQuery {
                position_id: Some("4HPwATDgc/ABMA".chars().take(10).collect()),
                ..query()
            },
        ),
        (
            "control characters",
            None,
            CardQuery {
                q: Some("a\u{7}b".into()),
                ..query()
            },
        ),
        (
            "eleven topics",
            None,
            CardQuery {
                topics: Some(
                    (0..11)
                        .map(|n| format!("t{n}"))
                        .collect::<Vec<_>>()
                        .join(","),
                ),
                ..query()
            },
        ),
        (
            "a tag too long",
            None,
            CardQuery {
                tag: Some("x".repeat(65)),
                ..query()
            },
        ),
    ];
    for (name, deck, q) in refused {
        record(t, name, facade.search_cards(deck, q).await).expect_err(name);
    }
    record(
        t,
        "a sort and a cursor",
        facade
            .search_cards_sorted(
                None,
                CardQuery {
                    after: Some(every[0]),
                    ..query()
                },
                Some((CardTableSort::Question, false)),
            )
            .await,
    )
    .unwrap_err();

    found(facade, t, "deck Zeta", Some(zeta), query()).await;
    found(
        facade,
        t,
        "deck Rollouts by filter, page 2",
        None,
        CardQuery {
            deck_id: Some(rollouts),
            page: Some(2),
            limit: Some(25),
            ..CardQuery::default()
        },
    )
    .await;
    found(
        facade,
        t,
        "without a deck",
        None,
        CardQuery {
            without_deck: Some(true),
            ..query()
        },
    )
    .await;
    for kind in [
        CardKind::Anki,
        CardKind::Checker,
        CardKind::CubeOffer,
        CardKind::CubeResponse,
    ] {
        record(
            t,
            &format!("kind {kind:?}"),
            facade
                .search_cards(
                    None,
                    CardQuery {
                        kind: Some(kind),
                        ..query()
                    },
                )
                .await,
        )
        .unwrap();
    }
    for status in [
        CardReviewState::New,
        CardReviewState::Due,
        CardReviewState::Reviewed,
    ] {
        found(
            facade,
            t,
            &format!("status {status:?}"),
            None,
            CardQuery {
                status: Some(status),
                ..query()
            },
        )
        .await;
    }
    let mut planned = 0;
    for plan in [
        GamePlan::Opening,
        GamePlan::PureRace,
        GamePlan::Racing,
        GamePlan::Attacking,
        GamePlan::Priming,
        GamePlan::Anchoring,
    ] {
        let page = record(
            t,
            &format!("game plan {plan:?}"),
            facade
                .search_cards(
                    None,
                    CardQuery {
                        game_plan: Some(plan),
                        ..query()
                    },
                )
                .await,
        )
        .unwrap();
        planned += page.total;
    }
    assert!(planned > 0, "a game plan holds cards");
    let filters = [
        (
            "position id",
            CardQuery {
                position_id: Some(ids.position_id.clone()),
                ..query()
            },
        ),
        (
            "player in capitals",
            CardQuery {
                player: Some(ids.player.to_uppercase()),
                ..query()
            },
        ),
        (
            "topic with descendants",
            CardQuery {
                topics: Some("anki".into()),
                ..query()
            },
        ),
        (
            "two topics",
            CardQuery {
                topics: Some("anki, flash".into()),
                ..query()
            },
        ),
        (
            "note comment",
            CardQuery {
                comment: Some("RACE TO".into()),
                ..query()
            },
        ),
        (
            "note comment, not ASCII",
            CardQuery {
                comment: Some("FRÜH".into()),
                ..query()
            },
        ),
        (
            "note comment, capitals not ASCII",
            CardQuery {
                comment: Some("ärger".into()),
                ..query()
            },
        ),
        (
            "note comment on a game, cards without a position",
            CardQuery {
                comment: Some("delta game".into()),
                ..query()
            },
        ),
        (
            "note comment on a decision move",
            CardQuery {
                comment: Some("zeta move".into()),
                ..query()
            },
        ),
        (
            "player, not ASCII",
            CardQuery {
                player: Some("örjan".into()),
                ..query()
            },
        ),
        (
            "text: the second player, not ASCII",
            CardQuery {
                q: Some("ÜNAL".into()),
                ..query()
            },
        ),
        (
            "text: a match id",
            CardQuery {
                q: Some(ids.match_code.clone()),
                ..query()
            },
        ),
        (
            "text: a deck, not ASCII",
            CardQuery {
                q: Some("übung".into()),
                ..query()
            },
        ),
        (
            "note tag",
            CardQuery {
                tag: Some("race".into()),
                ..query()
            },
        ),
        (
            "card tag",
            CardQuery {
                tag: Some("cubeless".into()),
                ..query()
            },
        ),
        (
            "text: a player",
            CardQuery {
                q: Some(ids.player.to_uppercase()),
                ..query()
            },
        ),
        (
            "text: a prompt",
            CardQuery {
                q: Some("CHECKER PLAY".into()),
                ..query()
            },
        ),
        (
            "text: a position id",
            CardQuery {
                q: Some(ids.position_id.to_lowercase()),
                ..query()
            },
        ),
        (
            "text: a deck",
            CardQuery {
                q: Some("COPIES".into()),
                ..query()
            },
        ),
        (
            "text: a note",
            CardQuery {
                q: Some("race to".into()),
                ..query()
            },
        ),
        (
            "text: a card tag",
            CardQuery {
                q: Some("anki::".into()),
                ..query()
            },
        ),
        (
            "Zeta, due checker plays",
            CardQuery {
                deck_id: Some(zeta),
                kind: Some(CardKind::Checker),
                status: Some(CardReviewState::Due),
                ..query()
            },
        ),
    ];
    for (name, q) in filters {
        found(facade, t, name, None, q).await;
    }
    for (name, q) in [
        (
            "player of the other side, not ASCII",
            CardQuery {
                player: Some("ünal".into()),
                ..query()
            },
        ),
        (
            "note comment: a literal pattern",
            CardQuery {
                comment: Some("%".into()),
                ..query()
            },
        ),
        (
            "note comment on the other side's move",
            CardQuery {
                comment: Some("epsilon".into()),
                ..query()
            },
        ),
        (
            "two topics no card has",
            CardQuery {
                topics: Some("anki, cubeless".into()),
                ..query()
            },
        ),
    ] {
        record(t, name, facade.search_cards(None, q).await).unwrap();
    }
    record(
        t,
        "move note tag",
        facade
            .search_cards(
                None,
                CardQuery {
                    tag: Some("zz".into()),
                    ..query()
                },
            )
            .await,
    )
    .unwrap();
    let pattern = record(
        t,
        "text: a literal pattern",
        facade
            .search_cards(
                None,
                CardQuery {
                    q: Some("50%_".into()),
                    ..query()
                },
            )
            .await,
    )
    .unwrap();
    assert_eq!(pattern.total, 0);
    let noted = record(
        t,
        "noted card",
        facade
            .search_cards(
                None,
                CardQuery {
                    tag: Some("plan".into()),
                    ..query()
                },
            )
            .await,
    )
    .unwrap();
    assert!(
        noted
            .items
            .iter()
            .any(|item| !item.browse.comment_excerpt.is_empty() && !item.browse.tags.is_empty())
    );

    for (sort, label) in [
        (CardTableSort::Question, "question"),
        (CardTableSort::Tags, "tags"),
    ] {
        for descending in [false, true] {
            for page in [1, 2] {
                record(
                    t,
                    &format!("by {label}, descending {descending}, page {page}"),
                    facade
                        .search_cards_sorted(
                            None,
                            CardQuery {
                                page: Some(page),
                                limit: Some(40),
                                ..CardQuery::default()
                            },
                            Some((sort, descending)),
                        )
                        .await,
                )
                .unwrap();
            }
            record(
                t,
                &format!("Zeta by {label}, descending {descending}"),
                facade
                    .search_cards_sorted(Some(zeta), query(), Some((sort, descending)))
                    .await,
            )
            .unwrap();
        }
    }

    for (name, id) in [
        ("card with notes", ids.noted),
        ("card with notes of two kinds", ids.two_notes),
        ("Anki card", ANKI),
        ("cubeless card", CUBELESS),
        ("shared card", ids.cube.0),
    ] {
        record(t, &format!("view: {name}"), facade.get_card(id).await).unwrap();
        record(
            t,
            &format!("preview: {name}"),
            facade.preview_card(id).await,
        )
        .unwrap();
    }
    record(t, "view: missing", facade.get_card(MISSING).await).unwrap_err();
    record(t, "preview: missing", facade.preview_card(MISSING).await).unwrap_err();
    record(
        t,
        "preview: in a competition",
        facade.preview_card(BLOCKED).await,
    )
    .unwrap_err();
}

/// A checker card with answers its saved analysis or its rules grade: the
/// best play, which the analysis grades, and another legal play.
pub(super) struct Graded {
    pub(super) id: Uuid,
    pub(super) best: Value,
    pub(super) other: Value,
}

/// The card `id`, whose saved analysis has one best candidate, with its
/// answers.
pub(super) async fn graded(facade: &BackendFacade, id: Uuid) -> Graded {
    let position = facade.get_card(id).await.unwrap().card.position.unwrap();
    let answer = facade.preview_card(id).await.unwrap();
    let best = &answer.solution.unwrap().candidates[0].notation;
    let target = crate::move_assessments::after_play(&position, best).unwrap();
    let board: [i32; 26] = position.board.as_slice().try_into().unwrap();
    let dice: [i32; 2] = position.dice.as_slice().try_into().unwrap();
    let other = crate::backgammon::checker_paths(&board, position.player, dice)
        .unwrap()
        .into_iter()
        .find(|path| path.board != target)
        .unwrap();
    let steps = |path| {
        let steps: Vec<_> = crate::backgammon::checker_turn_from_path(path, position.player)
            .steps
            .into_iter()
            .map(|(from, to)| crate::play::PlayStep { from, to })
            .collect();
        json!({"kind": "checker", "steps": steps})
    };
    Graded {
        id,
        best: json!({"kind": "checker", "steps": steps_to(&position, best).unwrap()}),
        other: steps(&other),
    }
}

async fn suggestions(
    facade: &BackendFacade,
    t: &mut Transcript,
    ids: &Targets,
    alpha: Uuid,
    zeta: Uuid,
) {
    let results = ids.results;
    let suggest = |player, min_loss| SuggestionQuery {
        match_id: results,
        player,
        min_loss,
    };
    let all = record(
        t,
        "suggestions",
        facade.suggest_cards(alpha, suggest(None, 0.0)).await,
    )
    .unwrap();
    assert!(all.has_analysis && !all.items.is_empty(), "{all:?}");
    for (name, player, loss) in [
        ("suggestions for player 0", Some(0), 0.0),
        ("suggestions for player 1 above a loss", Some(1), 0.02),
    ] {
        record(
            t,
            name,
            facade.suggest_cards(alpha, suggest(player, loss)).await,
        )
        .unwrap();
    }
    let unanalysed = record(
        t,
        "suggestions: a match without a native analysis",
        facade
            .suggest_cards(
                alpha,
                SuggestionQuery {
                    match_id: ids.unanalysed,
                    ..suggest(None, 0.0)
                },
            )
            .await,
    )
    .unwrap();
    assert!(!unanalysed.has_analysis);
    for (name, deck, query) in [
        (
            "suggestions: a collection-only copy",
            alpha,
            SuggestionQuery {
                match_id: ids.collection_copy,
                ..suggest(None, 0.0)
            },
        ),
        ("suggestions: a negative loss", alpha, suggest(None, -1.0)),
        ("suggestions: player 2", alpha, suggest(Some(2), 0.0)),
        ("suggestions: missing deck", MISSING, suggest(None, 0.0)),
        (
            "suggestions: missing match",
            alpha,
            SuggestionQuery {
                match_id: MISSING,
                ..suggest(None, 0.0)
            },
        ),
    ] {
        record(t, name, facade.suggest_cards(deck, query).await).unwrap_err();
    }
    let chosen: Vec<SuggestionReference> = all
        .items
        .iter()
        .take(2)
        .map(|item| item.reference)
        .collect();
    let save = |decisions: Vec<SuggestionReference>| SaveSuggestions {
        match_id: results,
        decisions,
    };
    record(
        t,
        "save suggestions",
        facade
            .save_suggested_cards(alpha, save(chosen.clone()))
            .await,
    )
    .unwrap();
    let unknown = SuggestionReference {
        decision_no: 9999,
        ..chosen[0]
    };
    for (name, decisions) in [
        ("save suggestions: repeated", vec![chosen[0], chosen[0]]),
        ("save suggestions: none", vec![]),
        ("save suggestions: unknown", vec![chosen[0], unknown]),
    ] {
        record(
            t,
            name,
            facade.save_suggested_cards(alpha, save(decisions)).await,
        )
        .unwrap_err();
    }
    let again = record(
        t,
        "suggestions after saving",
        facade.suggest_cards(alpha, suggest(None, 0.0)).await,
    )
    .unwrap();
    assert!(again.items.iter().any(|item| item.in_deck));
    record(
        t,
        "suggestions for another deck",
        facade.suggest_cards(zeta, suggest(None, 0.0)).await,
    )
    .unwrap();
}

async fn reviews(
    facade: &BackendFacade,
    t: &mut Transcript,
    graded: &Graded,
    decks: [Uuid; 3],
    graded_deck: Uuid,
) {
    let [zeta, alpha, rollouts] = decks;
    let next = async |t: &mut Transcript, name: &str, deck| {
        record(t, name, facade.next_fsrs_card(deck).await).unwrap()
    };
    for (name, deck) in [("Zeta", zeta), ("alpha", alpha), ("Rollouts", rollouts)] {
        next(t, &format!("next of {name}"), deck).await;
    }
    record(
        t,
        "next of a missing deck",
        facade.next_fsrs_card(MISSING).await,
    )
    .unwrap_err();

    // A review of the legacy copy.
    let grade = |session_id, n, rating| ReviewCard {
        session_id,
        request_id: request(n),
        rating,
    };
    record(t, "reveal: stale", facade.reveal_fsrs_card(LEGACY, 1).await).unwrap_err();
    record(
        t,
        "reveal: missing",
        facade.reveal_fsrs_card(MISSING, 0).await,
    )
    .unwrap_err();
    let revealed = record(t, "reveal", facade.reveal_fsrs_card(LEGACY, 2).await).unwrap();
    record(
        t,
        "rate: not revealed",
        facade
            .submit_fsrs_grade(LEGACY, grade(MISSING, 1, Rating::Good))
            .await,
    )
    .unwrap_err();
    record(
        t,
        "rate: missing card",
        facade
            .submit_fsrs_grade(MISSING, grade(revealed.session_id, 1, Rating::Good))
            .await,
    )
    .unwrap_err();
    let rated = record(
        t,
        "rate",
        facade
            .submit_fsrs_grade(LEGACY, grade(revealed.session_id, 1, Rating::Good))
            .await,
    )
    .unwrap();
    assert_eq!(rated.version, 3);
    record(
        t,
        "rate: repeated",
        facade
            .submit_fsrs_grade(LEGACY, grade(revealed.session_id, 1, Rating::Good))
            .await,
    )
    .unwrap();
    record(
        t,
        "rate: repeated with another rating",
        facade
            .submit_fsrs_grade(LEGACY, grade(revealed.session_id, 1, Rating::Easy))
            .await,
    )
    .unwrap_err();
    record(
        t,
        "rate: stale session",
        facade
            .submit_fsrs_grade(LEGACY, grade(revealed.session_id, 2, Rating::Hard))
            .await,
    )
    .unwrap_err();
    let again = record(t, "reveal again", facade.reveal_fsrs_card(LEGACY, 3).await).unwrap();
    record(
        t,
        "rate: repeated in another session",
        facade
            .submit_fsrs_grade(LEGACY, grade(again.session_id, 1, Rating::Good))
            .await,
    )
    .unwrap_err();
    record(
        t,
        "rate again",
        facade
            .submit_fsrs_grade(LEGACY, grade(again.session_id, 3, Rating::Easy))
            .await,
    )
    .unwrap();

    for (name, review) in [
        (
            "rate: a request of another card",
            grade(revealed.session_id, 1, Rating::Good),
        ),
        (
            "rate: a session of another card",
            grade(again.session_id, 7, Rating::Good),
        ),
    ] {
        record(t, name, facade.submit_fsrs_grade(CUBELESS, review).await).unwrap_err();
    }
    record(
        t,
        "rate: a first attempt past its session's day",
        facade
            .submit_fsrs_grade(POSITIONLESS, grade(OLD_ATTEMPT, 8, Rating::Good))
            .await,
    )
    .unwrap();
    record(
        t,
        "rate: an expired session",
        facade
            .submit_fsrs_grade(CUBELESS, grade(EXPIRED, 6, Rating::Good))
            .await,
    )
    .unwrap_err();
    // The Anki card and the cubeless card, each with an earlier review.
    for (name, id, version, n, rating) in [
        ("Anki card", ANKI, 0, 4, Rating::Hard),
        ("cubeless card", CUBELESS, 0, 5, Rating::Again),
    ] {
        let revealed = record(
            t,
            &format!("reveal the {name}"),
            facade.reveal_fsrs_card(id, version).await,
        )
        .unwrap();
        record(
            t,
            &format!("rate the {name}"),
            facade
                .submit_fsrs_grade(id, grade(revealed.session_id, n, rating))
                .await,
        )
        .unwrap();
    }
    record(t, "overview after reviews", facade.study_overview().await).unwrap();

    // First attempts.
    let (cube, answer, other) = (&graded.id, &graded.best, &graded.other);
    let attempt = |expected_version, n, answer: &Value| CardAttemptRequest {
        expected_version,
        request_id: request(n),
        answer: serde_json::from_value(answer.clone()).unwrap(),
    };
    record(
        t,
        "attempt: stale",
        facade
            .submit_fsrs_attempt(*cube, attempt(1, 10, answer))
            .await,
    )
    .unwrap_err();
    record(
        t,
        "attempt: missing",
        facade
            .submit_fsrs_attempt(MISSING, attempt(0, 10, answer))
            .await,
    )
    .unwrap_err();
    record(
        t,
        "attempt: Anki card",
        facade
            .submit_fsrs_attempt(ANKI, attempt(1, 10, answer))
            .await,
    )
    .unwrap_err();
    record(
        t,
        "attempt: in a competition",
        facade
            .submit_fsrs_attempt(BLOCKED, attempt(0, 10, answer))
            .await,
    )
    .unwrap_err();
    // A reveal before the attempt: its session cannot rate the card once
    // the attempt is saved.
    let before = record(
        t,
        "reveal before the attempt",
        facade.reveal_fsrs_card(*cube, 0).await,
    )
    .unwrap();
    let attempted = record(
        t,
        "attempt",
        facade
            .submit_fsrs_attempt(*cube, attempt(0, 10, answer))
            .await,
    )
    .unwrap();
    record(
        t,
        "attempt: repeated",
        facade
            .submit_fsrs_attempt(*cube, attempt(0, 10, answer))
            .await,
    )
    .unwrap();
    for (name, request) in [
        ("attempt: another request", attempt(0, 11, answer)),
        ("attempt: another answer", attempt(0, 10, other)),
    ] {
        record(t, name, facade.submit_fsrs_attempt(*cube, request).await).unwrap_err();
    }
    record(
        t,
        "reveal after the attempt",
        facade.reveal_fsrs_card(*cube, 0).await,
    )
    .unwrap();
    // No new cards today: the attempted card is offered all the same.
    record(
        t,
        "no new cards",
        facade.update_learning_preferences(preferences(0)).await,
    )
    .unwrap();
    let offered = next(t, "next of the attempted card's deck", graded_deck).await;
    assert_eq!(offered.card.as_ref().map(|card| card.id), Some(*cube));
    assert!(offered.active_attempt.is_some());
    record(
        t,
        "rate: the reveal before the attempt",
        facade
            .submit_fsrs_grade(*cube, grade(before.session_id, 12, Rating::Good))
            .await,
    )
    .unwrap_err();
    record(
        t,
        "rate the attempt",
        facade
            .submit_fsrs_grade(
                *cube,
                grade(attempted.revealed.session_id, 13, Rating::Good),
            )
            .await,
    )
    .unwrap();
    record(
        t,
        "attempt: an earlier version",
        facade
            .submit_fsrs_attempt(*cube, attempt(0, 10, answer))
            .await,
    )
    .unwrap_err();
    record(
        t,
        "attempt the next version",
        facade
            .submit_fsrs_attempt(*cube, attempt(1, 14, answer))
            .await,
    )
    .unwrap();

    for (name, deck) in [("Zeta", zeta), ("alpha", alpha), ("Rollouts", rollouts)] {
        next(t, &format!("next of {name} at the end"), deck).await;
    }
    record(t, "overview at the end", facade.study_overview().await).unwrap();
}

async fn study(facade: &BackendFacade, t: &mut Transcript, ids: &Targets) {
    let decks = record(t, "decks", facade.list_decks().await).unwrap();
    let deck = |name: &str| decks.iter().find(|deck| deck.name == name).unwrap().id;
    let (zeta, alpha, rollouts) = (deck("Zeta"), deck("alpha"), deck("Rollouts"));
    record(t, "preferences", facade.get_learning_preferences().await).unwrap();
    record(
        t,
        "preferences: too many",
        facade.update_learning_preferences(preferences(1001)).await,
    )
    .unwrap_err();
    record(
        t,
        "preferences: three",
        facade.update_learning_preferences(preferences(3)).await,
    )
    .unwrap();
    record(
        t,
        "preferences again",
        facade.get_learning_preferences().await,
    )
    .unwrap();
    record(t, "overview", facade.study_overview().await).unwrap();
    search(facade, t, ids, zeta, rollouts).await;
    suggestions(facade, t, ids, alpha, zeta).await;
    let graded = graded(facade, ids.position_card).await;
    let deck = decks
        .iter()
        .find(|deck| deck.name == ids.position_deck)
        .unwrap()
        .id;
    reviews(facade, t, &graded, [zeta, alpha, rollouts], deck).await;
}

/// Rows the scenario writes: PostgreSQL and SQLite forms. Cards are named by
/// signature.
const TABLES: [(&str, &str, &str); 5] = [
    (
        "cards",
        "SELECT json_build_array(c.signature, c.version, c.review_count, c.anki_review_count,
             round(c.stability::numeric, 6), round(c.difficulty::numeric, 6),
             c.last_review IS NOT NULL, c.due_at > c.created_at, c.updated_at > c.created_at,
             to_json(c.tags))::text
         FROM learning_cards c ORDER BY c.signature COLLATE \"C\"",
        "SELECT json_array(c.signature, c.version, c.review_count, c.anki_review_count,
             round(c.stability, 6), round(c.difficulty, 6),
             json(iif(c.last_review IS NOT NULL, 'true', 'false')),
             json(iif(c.due_at > c.created_at, 'true', 'false')),
             json(iif(c.updated_at > c.created_at, 'true', 'false')), json(c.tags))
         FROM learning_cards c ORDER BY c.signature",
    ),
    (
        "review sessions",
        "SELECT json_build_array(c.signature, s.card_version, s.attempt_request_id,
             s.attempt_input, s.attempt_result, s.expires_at > now())::text
         FROM review_sessions s JOIN learning_cards c ON c.id = s.card_id
         ORDER BY c.signature COLLATE \"C\", s.card_version, s.attempt_request_id NULLS FIRST,
             s.expires_at",
        "SELECT json_array(c.signature, s.card_version, nd_uuid(s.attempt_request_id),
             json(s.attempt_input), json(s.attempt_result),
             json(iif(s.expires_at > CAST(unixepoch('subsec') * 1000000 AS INTEGER),
                 'true', 'false')))
         FROM review_sessions s JOIN learning_cards c ON c.id = s.card_id
         ORDER BY c.signature, s.card_version, s.attempt_request_id, s.expires_at",
    ),
    (
        "reviews",
        "SELECT json_build_array(c.signature, r.request_id, r.rating, r.result - 'due_at')::text
         FROM card_reviews r JOIN learning_cards c ON c.id = r.card_id
         ORDER BY c.signature COLLATE \"C\", r.reviewed_at",
        "SELECT json_array(c.signature, nd_uuid(r.request_id), r.rating,
             json_remove(r.result, '$.due_at'))
         FROM card_reviews r JOIN learning_cards c ON c.id = r.card_id
         ORDER BY c.signature, r.reviewed_at",
    ),
    (
        "game plans",
        "SELECT json_build_array(c.signature, g.classifier, g.game_plan)::text
         FROM learning_card_game_plans g JOIN learning_cards c ON c.id = g.card_id
         ORDER BY c.signature COLLATE \"C\", g.classifier COLLATE \"C\"",
        "SELECT json_array(c.signature, g.classifier, g.game_plan)
         FROM learning_card_game_plans g JOIN learning_cards c ON c.id = g.card_id
         ORDER BY c.signature, g.classifier",
    ),
    (
        "preferences",
        "SELECT json_build_array(new_cards_per_day)::text FROM learning_preferences",
        "SELECT json_array(new_cards_per_day) FROM learning_preferences",
    ),
];

/// The scenario left rows of each kind it is meant to compare.
fn covered(name: &str, rows: &[Value]) {
    assert!(!rows.is_empty(), "{name} holds no rows");
    if name == "review sessions" {
        assert!(
            rows.iter().any(|row| !row[4].is_null()),
            "an attempt was saved"
        );
    }
    if name == "game plans" {
        assert!(
            rows.iter().any(|row| !row[2].is_null()),
            "a card has a plan"
        );
    }
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn card_search_and_reviews_match_postgres(pool: PgPool) {
    seed(&pool).await;
    seed_positions(&pool).await;
    let ids = seed_study(&pool).await;
    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;

    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    let mut expected = Transcript::default();
    Box::pin(study(&postgres, &mut expected, &ids)).await;
    for (name, sql, _) in TABLES {
        let rows = rows_on_postgres(&pool, sql).await;
        expected.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }

    let mut found = Transcript::default();
    Box::pin(study(&library.facade, &mut found, &ids)).await;
    for (name, _, sql) in TABLES {
        let rows = library
            .store()
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, sql)?) })
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
        covered(name, &rows);
        found.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }
    library.close().await;
    parity::require_same(&found, &expected);
}
