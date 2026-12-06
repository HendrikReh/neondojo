use super::*;
use fsrs::{FSRS, FSRSItem, FSRSReview, MemoryState};

/// The FSRS memory a card reaches through Anki `reviews`, given as Anki review
/// ids (milliseconds since the epoch) with their ratings in chronological
/// order, and the time of the last one. None without reviews.
pub(super) fn replay_anki(
    reviews: &[(i64, Rating)],
) -> anyhow::Result<Option<(MemoryState, DateTime<Utc>)>> {
    let mut last: Option<DateTime<Utc>> = None;
    let mut items = Vec::with_capacity(reviews.len());
    for &(id, rating) in reviews {
        let at = DateTime::from_timestamp_millis(id)
            .ok_or_else(|| anyhow::anyhow!("Anki review time is out of range"))?;
        let delta_t = last.map_or(0, |previous| (at - previous).num_days().max(0) as u32);
        items.push(FSRSReview {
            rating: rating.fsrs(),
            delta_t,
        });
        last = Some(at);
    }
    let Some(last) = last else {
        return Ok(None);
    };
    let memory = FSRS::default().memory_state(FSRSItem { reviews: items }, None)?;
    Ok(Some((memory, last)))
}

fn next(row: &CardRow, now: DateTime<Utc>) -> anyhow::Result<fsrs::NextStates> {
    let memory = row
        .stability
        .zip(row.difficulty)
        .map(|(stability, difficulty)| MemoryState {
            stability: stability as f32,
            difficulty: difficulty as f32,
        });
    let elapsed = row
        .last_review
        .map(|at| (now - at).num_days().max(0) as u32)
        .unwrap_or(0);
    Ok(FSRS::default().next_states(memory, 0.9, elapsed)?)
}
fn seconds(days: f32) -> i64 {
    (days.round().max(1.0) as i64).saturating_mul(86400)
}
fn intervals(row: &CardRow, states: &fsrs::NextStates) -> RatingIntervals {
    let good = seconds(states.good.interval);
    RatingIntervals {
        again: 60,
        hard: if row.review_count + row.anki_review_count == 0 {
            600
        } else {
            seconds(states.hard.interval).min(good)
        },
        good,
        easy: seconds(states.easy.interval).max(good + 86400),
    }
}
pub(super) fn previews(row: &CardRow, now: DateTime<Utc>) -> anyhow::Result<RatingIntervals> {
    Ok(intervals(row, &next(row, now)?))
}
pub(super) fn rate(
    row: &CardRow,
    rating: Rating,
    now: DateTime<Utc>,
) -> anyhow::Result<ReviewResult> {
    let states = next(row, now)?;
    let intervals = intervals(row, &states);
    let (state, interval) = match rating {
        Rating::Again => (states.again, intervals.again),
        Rating::Hard => (states.hard, intervals.hard),
        Rating::Good => (states.good, intervals.good),
        Rating::Easy => (states.easy, intervals.easy),
    };
    Ok(ReviewResult {
        card_id: row.id,
        version: row.version + 1,
        due_at: now + chrono::Duration::seconds(interval),
        interval_seconds: interval,
        stability: state.memory.stability as f64,
        difficulty: state.memory.difficulty as f64,
        review_count: row.review_count + 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ratings_follow_fsrs_with_learning_steps() {
        let now = Utc::now();
        let mut row = CardRow {
            id: Uuid::new_v4(),
            version: 0,
            payload: CardPayload::Anki(anki_flashcards::AnkiCard {
                kind: anki_flashcards::KIND.into(),
                prompt: String::new(),
            }),
            due_at: now,
            review_count: 0,
            anki_review_count: 0,
            stability: None,
            difficulty: None,
            last_review: None,
            tags: vec![],
            tags_version: 0,
        };
        let p = previews(&row, now).unwrap();
        assert_eq!(p.again, 60);
        assert_eq!(p.hard, 600);
        assert!(p.good >= 86400);
        assert!(p.easy > p.good);
        let expected = FSRS::default().next_states(None, 0.9, 0).unwrap();
        let result = rate(&row, Rating::Good, now).unwrap();
        assert_eq!(result.stability, expected.good.memory.stability as f64);
        row.review_count = result.review_count;
        row.version = result.version;
        row.stability = Some(result.stability);
        row.difficulty = Some(result.difficulty);
        row.last_review = Some(now);
        let later = now + chrono::Duration::days(10);
        let p = previews(&row, later).unwrap();
        assert!(p.again < p.hard && p.hard <= p.good && p.good < p.easy);
        let result = rate(&row, Rating::Easy, later).unwrap();
        assert_eq!(result.due_at, later + chrono::Duration::seconds(p.easy));
        assert_eq!(result.version, 2);
    }

    #[test]
    fn anki_history_replays_through_fsrs() {
        assert!(replay_anki(&[]).unwrap().is_none());
        let day = 86_400_000;
        let first = 1_760_000_000_000;
        // Two reviews on the first day, then one 3.5 days later: the gap
        // counts as 3 whole days.
        let history = [
            (first, Rating::Again),
            (first + 600_000, Rating::Good),
            (first + 3 * day + day / 2, Rating::Easy),
        ];
        let (memory, last) = replay_anki(&history).unwrap().unwrap();
        let expected = FSRS::default()
            .memory_state(
                FSRSItem {
                    reviews: vec![
                        FSRSReview {
                            rating: 1,
                            delta_t: 0,
                        },
                        FSRSReview {
                            rating: 3,
                            delta_t: 0,
                        },
                        FSRSReview {
                            rating: 4,
                            delta_t: 3,
                        },
                    ],
                },
                None,
            )
            .unwrap();
        assert_eq!(memory, expected);
        assert_eq!(
            last,
            DateTime::from_timestamp_millis(first + 3 * day + day / 2).unwrap()
        );
    }

    #[test]
    fn card_rated_after_anki_reviews_continues_their_schedule() {
        let day = 86_400_000;
        let first = 1_760_000_000_000;
        let history = [
            (first, Rating::Good),
            (first + 3 * day, Rating::Good),
            (first + 12 * day, Rating::Good),
        ];
        let (memory, last) = replay_anki(&history).unwrap().unwrap();
        let now = last + chrono::Duration::days(30);
        let blank = CardRow {
            id: Uuid::new_v4(),
            version: 1,
            payload: CardPayload::Anki(anki_flashcards::AnkiCard {
                kind: anki_flashcards::KIND.into(),
                prompt: String::new(),
            }),
            due_at: now,
            review_count: 0,
            anki_review_count: 3,
            stability: None,
            difficulty: None,
            last_review: None,
            tags: vec![],
            tags_version: 0,
        };
        let seeded = CardRow {
            stability: Some(f64::from(memory.stability)),
            difficulty: Some(f64::from(memory.difficulty)),
            last_review: Some(last),
            ..blank
        };
        let p = previews(&seeded, now).unwrap();
        let expected = FSRS::default().next_states(Some(memory), 0.9, 30).unwrap();
        assert_eq!(p.good, seconds(expected.good.interval));
        // Without the replay the card would restart at FSRS's first interval.
        let fresh = FSRS::default().next_states(None, 0.9, 0).unwrap();
        assert!(p.good > seconds(fresh.good.interval) * 5);
        let result = rate(&seeded, Rating::Good, now).unwrap();
        assert_eq!(result.review_count, 1);
        assert_eq!(result.stability, expected.good.memory.stability as f64);
    }

    #[test]
    fn anki_reviewed_card_uses_fsrs_hard_interval_instead_of_learning_step() {
        let now = Utc::now();
        let last_review = now - chrono::Duration::days(10);
        let row = CardRow {
            id: Uuid::new_v4(),
            version: 1,
            payload: CardPayload::Anki(anki_flashcards::AnkiCard {
                kind: anki_flashcards::KIND.into(),
                prompt: String::new(),
            }),
            due_at: now,
            review_count: 0,
            anki_review_count: 1,
            stability: Some(12.0),
            difficulty: Some(5.0),
            last_review: Some(last_review),
            tags: vec![],
            tags_version: 0,
        };
        let expected = FSRS::default()
            .next_states(
                Some(MemoryState {
                    stability: 12.0,
                    difficulty: 5.0,
                }),
                0.9,
                10,
            )
            .unwrap();
        let expected_good = seconds(expected.good.interval);
        let expected_hard = seconds(expected.hard.interval).min(expected_good);
        assert!(expected_hard > 600);
        let p = previews(&row, now).unwrap();
        assert_eq!(p.hard, expected_hard);
        let result = rate(&row, Rating::Hard, now).unwrap();
        assert_eq!(result.interval_seconds, expected_hard);
        assert_eq!(
            result.due_at,
            now + chrono::Duration::seconds(expected_hard)
        );
    }
}
