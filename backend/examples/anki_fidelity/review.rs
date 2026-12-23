//! Replay disposable Anki reviewer traces through the SQLite desktop facade.
use anyhow::{Context, Result, ensure};
use chrono::Utc;
use neondojo::{
    learning::{AddDeckCards, Rating, ReviewCard, Side},
    runtime::CoreRuntime,
};
use rusqlite::Connection;
use serde::Deserialize;
use std::{collections::BTreeMap, fs::File, path::Path};
use uuid::Uuid;

#[derive(Deserialize)]
struct Oracle {
    review_traces: Vec<Trace>,
    review_cutoffs: BTreeMap<i64, i64>,
}

#[derive(Deserialize)]
struct Trace {
    deck: String,
    actions: Vec<Action>,
}

#[derive(Deserialize)]
struct Action {
    new: i64,
    due: i64,
    advance: bool,
    rating: Option<Rating>,
    intervals: Option<[Vec<i64>; 4]>,
    memory: Option<[f64; 2]>,
    reps: Option<i64>,
}

pub(super) async fn compare(runtime: &CoreRuntime, library: &Path, reference: &Path) -> Result<()> {
    let oracle: Oracle = serde_json::from_reader(File::open(reference)?)?;
    ensure!(!oracle.review_traces.is_empty(), "missing reviewer traces");
    let db = Connection::open(library)?;
    let decks = runtime.facade().list_decks().await?;
    let mut homes = Vec::new();
    let mut all_cards = Vec::new();
    for trace in &oracle.review_traces {
        let home = decks
            .iter()
            .find(|deck| deck.name == trace.deck)
            .with_context(|| format!("missing imported home deck {}", trace.deck))?;
        let ids = db
            .prepare("SELECT card_id FROM deck_cards WHERE deck_id=?")?
            .query_map([home.id.as_bytes()], |r| Ok(Uuid::from_bytes(r.get(0)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        all_cards.extend_from_slice(&ids);
        homes.push((trace, home.id, ids));
    }
    let combined = share(runtime, "All tested home decks".to_owned(), all_cards).await?;
    let facade = runtime.facade();
    let mut remaining = (0, 0);
    for (trace, _, _) in &homes {
        let first = trace.actions.first().context("empty reference trace")?;
        remaining.0 += first.new;
        remaining.1 += first.due;
    }
    for (trace, home, ids) in homes {
        let first = &trace.actions[0];
        let available = facade.next_fsrs_card(combined).await?.counts;
        ensure!(
            (available.new_available, available.due) == remaining,
            "shared deck across home budgets before {}: native {:?}, Anki {remaining:?}",
            trace.deck,
            available
        );
        // Both memberships must match the one home Anki gives each card.
        let shared = share(runtime, format!("Shared {}", trace.deck), ids).await?;
        run_trace(runtime, &db, [home, shared], trace, &oracle.review_cutoffs)
            .await
            .with_context(|| format!("review trace for {}", trace.deck))?;
        remaining.0 -= first.new;
        remaining.1 -= first.due;
    }
    let exhausted = facade.next_fsrs_card(combined).await?;
    ensure!(
        exhausted.card.is_none()
            && exhausted.counts.new_available == 0
            && exhausted.counts.due == 0,
        "combined deck still offers cards after all home queues finished"
    );
    println!(
        "Matched {} Anki reviewer traces through home and shared deck memberships",
        oracle.review_traces.len()
    );
    Ok(())
}

async fn share(runtime: &CoreRuntime, name: String, cards: Vec<Uuid>) -> Result<Uuid> {
    let facade = runtime.facade();
    let shared = facade.create_deck(name).await?;
    facade
        .add_deck_cards(
            shared.id,
            AddDeckCards {
                expected_version: shared.version,
                card_ids: cards,
            },
        )
        .await?;
    Ok(shared.id)
}

async fn run_trace(
    runtime: &CoreRuntime,
    db: &Connection,
    decks: [Uuid; 2],
    trace: &Trace,
    cutoffs: &BTreeMap<i64, i64>,
) -> Result<()> {
    let facade = runtime.facade();
    let mut previous: Option<Uuid> = None;
    for (index, action) in trace.actions.iter().enumerate() {
        if action.advance {
            let id = previous.context("no previously graded learning card")?;
            // Only in this disposable library: mirror the due-time advance
            // used in Anki while preserving the native scheduler's state.
            let rows = db.execute(
                "UPDATE learning_cards SET due_at=?1 WHERE id=?2",
                rusqlite::params![Utc::now().timestamp_micros() - 1_000_000, id.as_bytes()],
            )?;
            ensure!(rows == 1, "could not advance the prior learning card");
        }
        let mut selected = None;
        for deck_id in decks {
            let next = facade.next_fsrs_card(deck_id).await?;
            ensure!(
                (next.counts.new_available, next.counts.due) == (action.new, action.due),
                "step {index} deck {deck_id}: native counts {:?}, Anki new {}, due {}",
                next.counts,
                action.new,
                action.due
            );
            ensure!(
                next.card.is_some() == action.rating.is_some(),
                "step {index} deck {deck_id}: queue availability differs"
            );
            // Alternate the membership used for grading so neither can
            // bypass the other's spent allowance.
            if deck_id == decks[index % 2] {
                selected = next.card;
            }
        }
        let Some(rating) = action.rating else {
            continue;
        };
        let card = selected.context("missing native card")?;
        if action.advance {
            ensure!(
                previous == Some(card.id),
                "step {index}: wrong learning card"
            );
        }
        for side in [Side::Front, Side::Back] {
            let face = facade.get_anki_card_face_parts(card.id, side).await?;
            ensure!(
                !face.reviewer_body().is_empty(),
                "Missing imported reviewer face"
            );
        }
        let reveal = facade.reveal_fsrs_card(card.id, card.version).await?;
        let expected = action
            .intervals
            .as_ref()
            .context("missing reference intervals")?;
        let preview = [
            reveal.intervals.again,
            reveal.intervals.hard,
            reveal.intervals.good,
            reveal.intervals.easy,
        ];
        for (button, (actual, observed)) in preview.iter().zip(expected).enumerate() {
            ensure!(
                observed.contains(actual),
                "step {index} button {}: native {actual}s, Anki {observed:?}",
                button + 1
            );
        }
        let before = Utc::now().timestamp();
        let (graded, _) = facade
            .grade_with_undo(
                card.id,
                ReviewCard {
                    session_id: reveal.session_id,
                    request_id: Uuid::new_v4(),
                    rating,
                },
            )
            .await?;
        let interval = match rating {
            Rating::Again => preview[0],
            Rating::Hard => preview[1],
            Rating::Good => preview[2],
            Rating::Easy => preview[3],
        };
        ensure!(
            graded.interval_seconds == interval,
            "step {index}: preview {interval}s, submitted {}s",
            graded.interval_seconds
        );
        let due = graded.due_at.timestamp();
        if let Some(expected_cutoff) = cutoffs.get(&interval) {
            ensure!(
                due == *expected_cutoff,
                "step {index}: due {due}, Anki study-day cutoff {expected_cutoff}"
            );
        } else {
            // Anki 25.9.4 answering/learning.rs::learning_ivl_with_fuzz().
            // The preview is exact; only the saved intraday due time is fuzzed.
            let max_fuzz = (interval / 4).min(300).saturating_sub(1).max(0);
            let latest = Utc::now().timestamp() + interval + max_fuzz;
            ensure!(
                (before + interval..=latest).contains(&due),
                "step {index}: due {due} outside Anki's intraday window for {interval}s"
            );
        }
        if let Some([s, d]) = action.memory {
            // Anki rounds memory in the stored card JSON to 4/3 decimal places.
            ensure!(
                (graded.stability - s).abs() < 0.001 && (graded.difficulty - d).abs() < 0.001,
                "step {index}: native FSRS ({}, {}), Anki ({s}, {d})",
                graded.stability,
                graded.difficulty
            );
        }
        let (stored_due, reps): (i64, i64) = db.query_row(
            "SELECT due_at,review_count+anki_review_count FROM learning_cards WHERE id=?",
            [card.id.as_bytes()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        ensure!(
            stored_due == graded.due_at.timestamp_micros() && Some(reps) == action.reps,
            "step {index}: persisted due {stored_due} or review count {reps} differs"
        );
        previous = Some(card.id);
    }
    Ok(())
}
