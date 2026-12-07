//! Parity of the Anki review sync and the automatic sync's store work on
//! PostgreSQL and on a library transferred from it: linked decks, their
//! history and settings, pauses, the deck's cards by note identity, the
//! reconciliation of both review histories, claims and finished attempts.
//! The answers of every call and the rows they leave behind are compared.
//!
//! Nothing here talks to AnkiConnect: the scenario hands the
//! reconciliation the reviews Anki would list, and claims and finishes
//! attempts itself. The seed adds to the card search seed links of three
//! decks, a full history, and reviews of two cards of Rollouts.

use super::{
    actions_tests::{rows_on_library, rows_on_postgres},
    browse_tests::seed,
    parity::{self, MISSING_GNUBG, Transcript},
    positions_tests::seed_positions,
    study_tests::{ANKI, MISSING, seed_study},
};
use crate::{
    api::{ApiError, AppState},
    domain_error::DomainError,
    facade::BackendFacade,
    learning::{
        SyncAction, SyncActionRequest, SyncOutcome,
        anki_auto_sync::{self, Retried},
        anki_review_sync,
    },
};
use axum::http::StatusCode;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::collections::HashMap;
use uuid::Uuid;

/// The links of Rollouts and alpha, due after it, to the collection
/// `key-a`, and of Rollout copies, paused, to `key-b`.
const LINKS: [Uuid; 3] = [
    Uuid::from_u128(0x11a),
    Uuid::from_u128(0x11b),
    Uuid::from_u128(0x11c),
];
/// Rollouts' failed attempts, two open and one resolved.
const FAILED: [Uuid; 3] = [
    Uuid::from_u128(0x4f1),
    Uuid::from_u128(0x4f2),
    Uuid::from_u128(0x4f3),
];
/// alpha's open error.
const ALPHA_FAILED: Uuid = Uuid::from_u128(0x4f4);
/// One of Rollouts' synced attempts.
const SYNCED: Uuid = Uuid::from_u128(0x4f5);
/// Review requests and sessions of the two reviewed cards.
fn request(n: u128) -> Uuid {
    Uuid::from_u128(0x5e5c_0000 + n)
}
/// The Anki id the review of the second card was exported under: the
/// time of the first card's second review, which must take the next one.
const EXPORTED: i64 = 1_767_258_000_000;
/// The first review's time, 2026-01-01 08:00:00 UTC, in milliseconds.
const FIRST: i64 = 1_767_254_400_000;

/// Rows the scenario reads, found on PostgreSQL before the transfer.
struct Targets {
    rollouts: Uuid,
    alpha: Uuid,
    copies: Uuid,
    zeta: Uuid,
    /// Two cards of Rollouts reviewed in NeonDojo.
    reviewed: [Uuid; 2],
}

async fn seed_sync(pool: &PgPool) -> Targets {
    let deck = async |name: &str| -> Uuid {
        sqlx::query_scalar("SELECT id FROM decks WHERE name = $1")
            .bind(name)
            .fetch_one(pool)
            .await
            .unwrap()
    };
    let rollouts = deck("Rollouts").await;
    let alpha = deck("alpha").await;
    let copies = deck("Rollout copies").await;
    let zeta = deck("Zeta").await;
    let reviewed: Vec<Uuid> = sqlx::query_scalar(
        "SELECT c.id FROM learning_cards c JOIN deck_cards dc ON dc.card_id = c.id
         WHERE dc.deck_id = $1
             AND NOT EXISTS (SELECT 1 FROM card_reviews r WHERE r.card_id = c.id)
         ORDER BY c.signature COLLATE \"C\" LIMIT 2",
    )
    .bind(rollouts)
    .fetch_all(pool)
    .await
    .unwrap();
    let [first, second] = [reviewed[0], reviewed[1]];

    let link = |deck: Uuid, link: Uuid, key: &str, extra: &str| {
        format!(
            "INSERT INTO anki_auto_sync (deck_id, link_id, profile, collection_key,
                 next_attempt_at, received_reviews, sent_reviews, last_outcome, last_problem,
                 last_synced_at, paused)
             VALUES ('{deck}', '{link}', 'User 1', '{key}', {extra})"
        )
    };
    let mut statements = vec![
        link(
            rollouts,
            LINKS[0],
            "key-a",
            "timestamptz '2026-01-01 08:00:00+00', 4, 7, 'failed', 'unreachable',
             timestamptz '2025-12-31 08:00:00+00', false",
        ),
        link(
            alpha,
            LINKS[1],
            "key-a",
            "timestamptz '2026-01-02 08:00:00+00', 0, 0, 'synced', NULL,
             timestamptz '2025-12-30 08:00:00+00', false",
        ),
        link(
            copies,
            LINKS[2],
            "key-b",
            "timestamptz '2026-01-01 08:00:00+00', 1, 1, NULL, NULL, NULL, true",
        ),
        // 97 synced attempts and three failed ones: the history is full.
        format!(
            "INSERT INTO anki_sync_history (id, deck_id, profile, finished_at, received_reviews,
                 sent_reviews, outcome)
             VALUES ('{SYNCED}', '{rollouts}', 'User 1', timestamptz '2025-12-01 08:00:30+00',
                 0, 0, 'synced')"
        ),
        format!(
            "INSERT INTO anki_sync_history (id, deck_id, profile, finished_at, received_reviews,
                 sent_reviews, outcome)
             SELECT gen_random_uuid(), '{rollouts}', 'User 1',
                 timestamptz '2025-12-01 08:00:00+00' + n * interval '1 minute', n % 3, n % 5,
                 'synced'
             FROM generate_series(1, 96) n"
        ),
        format!(
            "INSERT INTO anki_sync_history (id, deck_id, profile, finished_at, received_reviews,
                 sent_reviews, outcome, problem, error_detail, resolved_at)
             VALUES
                 ('{}', '{rollouts}', 'User 1', timestamptz '2025-12-31 08:00:00+00', 0, 0,
                     'failed', 'conflict', 'Resolve duplicate notes', NULL),
                 ('{}', '{rollouts}', 'User 1', timestamptz '2025-12-31 09:00:00+00', 1, 0,
                     'failed', 'timeout', 'AnkiConnect did not respond', NULL),
                 ('{}', '{rollouts}', 'User 1', timestamptz '2025-11-30 09:00:00+00', 0, 0,
                     'failed', 'unreachable', 'Open Anki', timestamptz '2025-12-01 08:00:00+00'),
                 ('{ALPHA_FAILED}', '{alpha}', 'User 1', timestamptz '2025-12-30 09:00:00+00',
                     0, 0, 'failed', 'anki_error', 'Anki failed', NULL)",
            FAILED[0], FAILED[1], FAILED[2]
        ),
    ];
    // Three reviews of the first card and one of the second, exported
    // before.
    for (n, card, rating, interval, difficulty, minutes) in [
        (1, first, "again", 600, 7.5, 0),
        (2, first, "good", 172_800, 6.0, 60),
        (3, first, "easy", 432_000, 4.0, 3000),
        (4, second, "good", 172_800, 5.0, 61),
    ] {
        statements.push(format!(
            "INSERT INTO review_sessions (id, card_id, card_version, expires_at)
             VALUES ('{}', '{card}', 0, timestamptz '2026-01-02 08:00:00+00')",
            request(100 + n)
        ));
        statements.push(format!(
            "INSERT INTO card_reviews (card_id, request_id, session_id, rating, result, reviewed_at)
             VALUES ('{card}', '{}', '{}', '{rating}',
                 '{{\"interval_seconds\": {interval}, \"difficulty\": {difficulty}}}',
                 timestamptz '2026-01-01 08:00:00+00' + {minutes} * interval '1 minute')",
            request(n),
            request(100 + n)
        ));
    }
    statements.push(format!(
        "INSERT INTO anki_review_exports (card_id, request_id, review_id)
         VALUES ('{second}', '{}', {EXPORTED})",
        request(4)
    ));
    for statement in statements {
        sqlx::query(&statement)
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }
    Targets {
        rollouts,
        alpha,
        copies,
        zeta,
        reviewed: [first, second],
    }
}

/// Times the scenario writes: after the seed's, before its far future.
fn written(time: &str) -> bool {
    chrono::DateTime::parse_from_rfc3339(time).is_ok_and(|time| {
        let year = chrono::Datelike::year(&time);
        time.to_utc() > chrono::DateTime::from_timestamp_micros(1_780_272_000_000_000).unwrap()
            && year < 2900
    })
}

fn blank_written(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(blank_written),
        Value::Object(fields) => {
            for (key, field) in fields.iter_mut() {
                match field {
                    Value::String(time) if key.ends_with("_at") && written(time) => {
                        *field = json!("written");
                    }
                    _ => blank_written(field),
                }
            }
        }
        _ => {}
    }
}

/// [`Transcript::step`] with the times the scenario writes blanked.
fn record<T: Serialize>(
    t: &mut Transcript,
    name: &str,
    outcome: Result<T, DomainError>,
) -> Result<T, DomainError> {
    match outcome {
        Ok(value) => {
            let mut json = serde_json::to_value(&value).unwrap();
            blank_written(&mut json);
            t.step::<Value>(name, Ok(json)).unwrap();
            Ok(value)
        }
        Err(error) => t.step::<T>(name, Err(error)),
    }
}

/// A review as AnkiConnect's `reviews.list` lists it.
fn remote(id: i64, card: &str, rating: &str, kind: &str, interval: Value, factor: u32) -> Value {
    json!({
        "id": id.to_string(), "cardId": card, "rating": rating, "interval": interval,
        "previousInterval": {"value": 0, "unit": "days"}, "factor": {"value": factor},
        "elapsedMs": 3000, "kind": kind
    })
}

fn days(value: u32) -> Value {
    json!({"value": value, "unit": "days"})
}

async fn claim(
    state: &AppState,
    t: &mut Transcript,
    name: &str,
    key: &str,
    requested: Option<Uuid>,
    retried: Retried,
) -> Option<anki_auto_sync::Claim> {
    let (shown, claimed) = match anki_auto_sync::claim(state, key, requested, retried).await {
        Ok(claim) => (
            Ok(claim.as_ref().map(|claim| (claim.deck(), claim.link()))),
            claim,
        ),
        Err(error) => (Err(error), None),
    };
    record(t, name, shown).ok();
    claimed
}

async fn sync(facade: &BackendFacade, t: &mut Transcript, targets: &Targets) {
    let state = facade.state();
    let Targets {
        rollouts,
        alpha,
        copies,
        zeta,
        reviewed: [first, second],
    } = *targets;

    record(t, "overview", facade.anki_sync_overview().await).unwrap();
    for (name, deck) in [
        ("Rollouts", rollouts),
        ("alpha", alpha),
        ("Zeta", zeta),
        ("missing", MISSING),
    ] {
        record(
            t,
            &format!("history of {name}"),
            facade.anki_sync_history(deck).await,
        )
        .ok();
        record(
            t,
            &format!("settings of {name}"),
            facade.get_anki_auto_sync(deck).await,
        )
        .ok();
    }
    let empty = facade.create_deck("Empty".into()).await.unwrap().id;
    for (name, deck) in [
        ("Rollouts", rollouts),
        ("alpha", alpha),
        ("Zeta", zeta),
        ("Empty", empty),
        ("missing", MISSING),
    ] {
        record(
            t,
            &format!("cards of {name}"),
            anki_review_sync::deck_cards(state, deck).await,
        )
        .ok();
    }

    // Claims.
    let finish = async |t: &mut Transcript,
                        name: &str,
                        claim: anki_auto_sync::Claim,
                        outcome: SyncOutcome,
                        error: Option<ApiError>| {
        record(
            t,
            name,
            anki_auto_sync::finish(state, claim, outcome, error).await,
        )
        .ok();
    };
    claim(
        state,
        t,
        "retry a synced attempt",
        "key-a",
        Some(rollouts),
        Retried::Entry(SYNCED),
    )
    .await;
    let first_claim = claim(state, t, "claim key-a", "key-a", None, Retried::None).await;
    let alpha_claim = claim(state, t, "claim key-a again", "key-a", None, Retried::None)
        .await
        .unwrap();
    finish(t, "alpha synced", alpha_claim, SyncOutcome::Synced, None).await;
    claim(
        state,
        t,
        "claim key-a a third time",
        "key-a",
        None,
        Retried::None,
    )
    .await;
    claim(
        state,
        t,
        "claim another collection",
        "key-z",
        None,
        Retried::None,
    )
    .await;
    claim(state, t, "claim paused key-b", "key-b", None, Retried::None).await;
    claim(
        state,
        t,
        "claim alpha for Rollouts' error",
        "key-a",
        Some(alpha),
        Retried::Entry(FAILED[0]),
    )
    .await;

    // A paused deck synced on request, resumed, and paused again.
    let paused = claim(
        state,
        t,
        "sync paused Rollout copies",
        "key-b",
        Some(copies),
        Retried::None,
    )
    .await
    .unwrap();
    let timeout = ApiError(StatusCode::GATEWAY_TIMEOUT, "x".repeat(400).into());
    finish(t, "time out", paused, SyncOutcome::Failed, Some(timeout)).await;
    // A failed attempt leaves the time of the last synced one.
    record(
        t,
        "settings of Rollout copies after the timeout",
        facade.get_anki_auto_sync(copies).await,
    )
    .unwrap();
    let action = |action, retry_of, include_result| SyncActionRequest {
        action,
        retry_of,
        include_result,
    };
    record(
        t,
        "resume Rollout copies",
        facade
            .anki_auto_sync_action(copies, action(SyncAction::Resume, None, false))
            .await,
    )
    .ok();
    // Resumed, it is due at once.
    let resumed = claim(
        state,
        t,
        "claim resumed key-b",
        "key-b",
        None,
        Retried::None,
    )
    .await
    .unwrap();
    finish(t, "resumed and synced", resumed, SyncOutcome::Synced, None).await;
    for (name, deck, request) in [
        (
            "pause Rollout copies",
            copies,
            action(SyncAction::Pause, None, false),
        ),
        (
            "pause it again",
            copies,
            action(SyncAction::Pause, None, false),
        ),
        ("pause Zeta", zeta, action(SyncAction::Pause, None, false)),
        (
            "pause a retry",
            copies,
            action(SyncAction::Pause, Some(FAILED[0]), false),
        ),
        (
            "pause with a result",
            copies,
            action(SyncAction::Pause, None, true),
        ),
        (
            "resume alpha",
            alpha,
            action(SyncAction::Resume, None, false),
        ),
    ] {
        record(t, name, facade.anki_auto_sync_action(deck, request).await).ok();
    }

    // Counts of a sync that sends.
    for (name, link) in [("its link", LINKS[0]), ("another link", LINKS[1])] {
        record(
            t,
            &format!("Rollouts linked by {name}"),
            anki_review_sync::linked(state, rollouts, link).await,
        )
        .ok();
        record(
            t,
            &format!("count reviews sent by {name}"),
            anki_review_sync::count_sent(state, rollouts, link, 3).await,
        )
        .ok();
    }
    record(
        t,
        "overview after counting",
        facade.anki_sync_overview().await,
    )
    .unwrap();

    // Reconciliation.
    let matched = HashMap::from([(first, "101".to_owned()), (second, "102".to_owned())]);
    // What NeonDojo sent before: reviews it sends take no time.
    let mut echo = remote(EXPORTED, "102", "good", "learning", days(2), 544);
    echo["elapsedMs"] = json!(0);
    let mut anki = vec![
        echo.clone(),
        remote(FIRST + 7_200_000, "101", "hard", "review", days(3), 2500),
        remote(FIRST + 7_200_001, "101", "good", "manual", days(4), 2500),
        remote(FIRST + 7_200_002, "101", "good", "filtered", days(4), 0),
        remote(
            FIRST + 7_200_003,
            "102",
            "again",
            "relearning",
            days(1),
            2500,
        ),
    ];
    let reconcile = async |t: &mut Transcript,
                           name: &str,
                           deck: Uuid,
                           matched: &HashMap<Uuid, String>,
                           anki: &[Value],
                           link: Option<Uuid>| {
        record(
            t,
            name,
            anki_review_sync::reconcile(state, deck, matched.clone(), anki.to_vec(), link).await,
        )
        .ok()
    };
    reconcile(
        t,
        "reconcile before Anki lists anything",
        rollouts,
        &matched,
        &[],
        Some(LINKS[0]),
    )
    .await;
    let (_, sent) = reconcile(t, "reconcile", rollouts, &matched, &anki, Some(LINKS[0]))
        .await
        .unwrap();
    reconcile(
        t,
        "reconcile again",
        rollouts,
        &matched,
        &anki,
        Some(LINKS[0]),
    )
    .await;
    // Once Anki lists what was sent, nothing more is sent.
    anki.extend(sent.iter().cloned().map(|mut review| {
        review["factor"] = json!({"value": review["factor"]["value"]});
        review
    }));
    reconcile(
        t,
        "reconcile after sending",
        rollouts,
        &matched,
        &anki,
        None,
    )
    .await;
    // A sync without a link receives, and leaves the link's counts.
    let mut manual = anki.clone();
    manual.push(remote(
        FIRST + 7_200_010,
        "101",
        "easy",
        "review",
        days(9),
        2500,
    ));
    reconcile(
        t,
        "a manual sync receiving",
        rollouts,
        &matched,
        &manual,
        None,
    )
    .await;
    let mut taken = anki.clone();
    taken[0]["elapsedMs"] = json!(1);
    reconcile(t, "an Anki id used twice", rollouts, &matched, &taken, None).await;
    let mut unrequested = anki.clone();
    unrequested.push(remote(FIRST + 9, "999", "good", "review", days(1), 2500));
    reconcile(
        t,
        "a review of another card",
        rollouts,
        &matched,
        &unrequested,
        None,
    )
    .await;
    let mut outside = matched.clone();
    outside.insert(ANKI, "103".into());
    reconcile(t, "a card of another deck", rollouts, &outside, &anki, None).await;
    reconcile(t, "another link", rollouts, &matched, &anki, Some(LINKS[1])).await;
    reconcile(t, "a missing deck", MISSING, &matched, &anki, None).await;
    reconcile(t, "no cards", alpha, &HashMap::new(), &[], Some(LINKS[1])).await;

    // Finished attempts.
    let failed = ApiError(StatusCode::CONFLICT, "Anki\nsaid no".into());
    finish(
        t,
        "fail",
        first_claim.unwrap(),
        SyncOutcome::Failed,
        Some(failed),
    )
    .await;
    // With the collection open, the overview reports the failure's problem.
    anki_auto_sync::open_collection(state, "key-a").await;
    record(
        t,
        "overview after the failure",
        facade.anki_sync_overview().await,
    )
    .unwrap();
    claim(
        state,
        t,
        "claim key-a after the failure",
        "key-a",
        None,
        Retried::None,
    )
    .await;
    let one = claim(
        state,
        t,
        "retry Rollouts' first error",
        "key-a",
        Some(rollouts),
        Retried::Entry(FAILED[0]),
    )
    .await
    .unwrap();
    finish(t, "retried one error", one, SyncOutcome::Synced, None).await;
    let retry = claim(
        state,
        t,
        "retry open errors",
        "key-a",
        Some(rollouts),
        Retried::OpenErrors,
    )
    .await
    .unwrap();
    finish(t, "retried", retry.clone(), SyncOutcome::Synced, None).await;
    finish(t, "retried twice", retry, SyncOutcome::Synced, None).await;
    record(
        t,
        "settings of Rollouts after the retry",
        facade.get_anki_auto_sync(rollouts).await,
    )
    .unwrap();
    claim(
        state,
        t,
        "retry a resolved error",
        "key-a",
        Some(rollouts),
        Retried::Entry(FAILED[0]),
    )
    .await;
    let alpha_claim = claim(
        state,
        t,
        "retry alpha's error",
        "key-a",
        Some(alpha),
        Retried::Entry(ALPHA_FAILED),
    )
    .await
    .unwrap();
    finish(t, "no matches", alpha_claim, SyncOutcome::NoMatches, None).await;
    record(
        t,
        "settings of alpha after no matches",
        facade.get_anki_auto_sync(alpha).await,
    )
    .unwrap();

    // Links.
    for (name, deck, profile, key) in [
        ("link Zeta", zeta, "User 2", "key-c"),
        ("link Zeta again", zeta, "User 3", "key-c"),
        ("link Rollouts elsewhere", rollouts, "User 2", "key-c"),
        (
            "link paused Rollout copies elsewhere",
            copies,
            "User 2",
            "key-c",
        ),
        ("link a missing deck", MISSING, "User 2", "key-c"),
    ] {
        record(
            t,
            name,
            anki_auto_sync::link(state, deck, profile, key).await,
        )
        .ok();
    }
    for (name, deck) in [("alpha", alpha), ("missing", MISSING)] {
        record(
            t,
            &format!("unlink {name}"),
            facade.update_anki_auto_sync(deck, false).await,
        )
        .ok();
    }
    record(
        t,
        "history of unlinked alpha",
        facade.anki_sync_history(alpha).await,
    )
    .ok();
    record(t, "overview at the end", facade.anki_sync_overview().await).unwrap();
    for (name, deck) in [("Rollouts", rollouts), ("Zeta", zeta)] {
        record(
            t,
            &format!("history of {name} at the end"),
            facade.anki_sync_history(deck).await,
        )
        .unwrap();
    }
}

/// The rows the scenario writes. Times compare as before or after the
/// seed's last.
const TABLES: [(&str, &str, &str); 5] = [
    (
        "links",
        "SELECT json_build_array(d.name, s.link_id::text, s.profile, s.collection_key,
             s.next_attempt_at > timestamptz '2026-06-01',
             CASE WHEN s.last_synced_at > timestamptz '2026-06-01' THEN 'later'
                 ELSE to_char(s.last_synced_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS') END,
             CASE WHEN s.last_received_at > timestamptz '2026-06-01' THEN 'later'
                 ELSE to_char(s.last_received_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS') END,
             s.last_outcome, s.last_problem, s.received_reviews, s.sent_reviews, s.paused,
             s.running_until IS NOT NULL)::text
         FROM anki_auto_sync s JOIN decks d ON d.id = s.deck_id ORDER BY d.name COLLATE \"C\"",
        "SELECT json_array(d.name, nd_uuid(s.link_id), s.profile, s.collection_key,
             json(iif(s.next_attempt_at > 1780272000000000, 'true', 'false')),
             iif(s.last_synced_at > 1780272000000000, 'later',
                 strftime('%Y-%m-%dT%H:%M:%S', s.last_synced_at / 1000000, 'unixepoch')),
             iif(s.last_received_at > 1780272000000000, 'later',
                 strftime('%Y-%m-%dT%H:%M:%S', s.last_received_at / 1000000, 'unixepoch')),
             s.last_outcome, s.last_problem, s.received_reviews, s.sent_reviews,
             json(iif(s.paused, 'true', 'false')),
             json(iif(s.running_until IS NOT NULL, 'true', 'false')))
         FROM anki_auto_sync s JOIN decks d ON d.id = s.deck_id ORDER BY d.name",
    ),
    (
        "history",
        "SELECT json_build_array(d.name, h.profile, h.received_reviews, h.sent_reviews,
             h.outcome, h.problem, h.error_detail, h.finished_at > timestamptz '2026-06-01',
             h.resolved_at IS NOT NULL,
             h.resolved_at IS NOT NULL AND h.resolved_at > timestamptz '2026-06-01')::text
         FROM anki_sync_history h JOIN decks d ON d.id = h.deck_id
         ORDER BY d.name COLLATE \"C\", h.finished_at, h.outcome, h.received_reviews",
        "SELECT json_array(d.name, h.profile, h.received_reviews, h.sent_reviews,
             h.outcome, h.problem, h.error_detail,
             json(iif(h.finished_at > 1780272000000000, 'true', 'false')),
             json(iif(h.resolved_at IS NOT NULL, 'true', 'false')),
             json(iif(h.resolved_at IS NOT NULL AND h.resolved_at > 1780272000000000,
                 'true', 'false')))
         FROM anki_sync_history h JOIN decks d ON d.id = h.deck_id
         ORDER BY d.name, h.finished_at, h.outcome, h.received_reviews",
    ),
    (
        "exports",
        "SELECT json_build_array(c.signature, e.request_id::text, e.review_id)::text
         FROM anki_review_exports e JOIN learning_cards c ON c.id = e.card_id
         ORDER BY e.review_id",
        "SELECT json_array(c.signature, nd_uuid(e.request_id), e.review_id)
         FROM anki_review_exports e JOIN learning_cards c ON c.id = e.card_id
         ORDER BY e.review_id",
    ),
    (
        "received",
        "SELECT json_build_array(c.signature, r.review_id, r.rating, c.anki_review_count)::text
         FROM anki_received_reviews r JOIN learning_cards c ON c.id = r.card_id
         ORDER BY r.review_id",
        "SELECT json_array(c.signature, r.review_id, r.rating, c.anki_review_count)
         FROM anki_received_reviews r JOIN learning_cards c ON c.id = r.card_id
         ORDER BY r.review_id",
    ),
    (
        "schedules",
        "SELECT json_build_array(c.signature, c.review_count, c.version,
             round(c.stability * 1000000)::bigint, round(c.difficulty * 1000000)::bigint,
             (extract(epoch FROM c.last_review) * 1000000)::bigint,
             (extract(epoch FROM c.due_at) * 1000000)::bigint)::text
         FROM learning_cards c WHERE c.anki_review_count > 0
         ORDER BY c.signature COLLATE \"C\"",
        "SELECT json_array(c.signature, c.review_count, c.version,
             CAST(round(c.stability * 1000000) AS INTEGER),
             CAST(round(c.difficulty * 1000000) AS INTEGER), c.last_review, c.due_at)
         FROM learning_cards c WHERE c.anki_review_count > 0
         ORDER BY c.signature",
    ),
];

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn anki_sync_matches_postgres(pool: PgPool) {
    seed(&pool).await;
    seed_positions(&pool).await;
    seed_study(&pool).await;
    let targets = seed_sync(&pool).await;

    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;
    let postgres = BackendFacade::new(AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    let mut expected = Transcript::default();
    Box::pin(sync(&postgres, &mut expected, &targets)).await;
    for (name, sql, _) in TABLES {
        let rows = rows_on_postgres(&pool, sql).await;
        expected.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }

    let mut found = Transcript::default();
    Box::pin(sync(&library.facade, &mut found, &targets)).await;
    for (name, _, sql) in TABLES {
        let rows = library
            .store()
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, sql)?) })
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
        assert!(!rows.is_empty(), "{name} has no rows");
        found.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }
    library.close().await;
    parity::require_same(&found, &expected);
}
