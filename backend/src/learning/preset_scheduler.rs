//! An imported deck's Anki v3 scheduler. The collection clock and persistent
//! card state are supplied by the caller so all four buttons share one snapshot.
use super::{CardRow, Rating};
use anyhow::{Result, ensure};
use fsrs::{FSRS, MemoryState, NextStates};
use rand::{Rng, SeedableRng, rngs::StdRng};
use serde::de::DeserializeOwned;
use serde_json::Value;

const DAY: i64 = 86_400;

#[derive(Clone, Debug)]
pub(super) struct Preset {
    pub(super) short_term_with_steps: bool,
    learn: Vec<i64>,
    relearn: Vec<i64>,
    pub(super) initial_ease: f32,
    easy_bonus: f32,
    hard_factor: f32,
    lapse_factor: f32,
    interval_factor: f32,
    max_interval: u32,
    min_lapse: u32,
    graduate_good: u32,
    graduate_easy: u32,
    pub(super) retention: f32,
    historical_retention: f32,
    parameters: Vec<f32>,
}

struct Settings {
    json: Value,
    modern: bool,
}

impl Settings {
    fn get<T: DeserializeOwned>(&self, legacy: &str, modern: &str) -> Option<T> {
        let path = if self.modern { modern } else { legacy };
        serde_json::from_value(self.json.pointer(path)?.clone()).ok()
    }

    fn bounded<T: DeserializeOwned + PartialOrd>(
        &self,
        legacy: &str,
        modern: &str,
        min: T,
        max: T,
        default: T,
    ) -> T {
        self.get(legacy, modern)
            .filter(|v| *v >= min && *v <= max)
            .unwrap_or(default)
    }

    fn steps(&self, legacy: &str, modern: &str, default: &[f32]) -> Vec<i64> {
        self.get::<Vec<f32>>(legacy, modern)
            .unwrap_or_else(|| default.to_vec())
            .into_iter()
            .map(|minutes| i64::from((minutes * 60.0) as u32))
            .collect()
    }
}

impl Preset {
    pub(super) fn set_desired_retention(&mut self, retention: Option<f32>) {
        if let Some(retention) = retention.filter(|value| (0.7..=0.99).contains(value)) {
            self.retention = retention;
        }
    }

    pub(super) fn from_settings(settings: &str, modern: bool) -> Result<Self> {
        let s = Settings {
            json: serde_json::from_str(settings)?,
            modern,
        };
        ensure!(s.json.is_object(), "Anki deck preset must be an object");
        let initial_ease = if modern {
            s.get("", "/initial_ease")
        } else {
            s.get::<f32>("/new/initialFactor", "").map(|v| v / 1000.0)
        }
        .filter(|v| (1.31..=5.0).contains(v))
        .unwrap_or(2.5);
        let parameters = [
            ("/fsrsParams6", "/fsrs_params_6"),
            ("/fsrsParams5", "/fsrs_params_5"),
            ("/fsrsWeights", "/fsrs_params_4"),
        ]
        .into_iter()
        .filter_map(|(old, new)| s.get::<Vec<f32>>(old, new))
        .find(|params| !params.is_empty())
        .unwrap_or_default();
        Ok(Self {
            short_term_with_steps: false,
            learn: s.steps("/new/delays", "/learn_steps", &[1., 10.]),
            relearn: s.steps("/lapse/delays", "/relearn_steps", &[10.]),
            initial_ease,
            easy_bonus: s.bounded("/rev/ease4", "/easy_multiplier", 1., 5., 1.3),
            hard_factor: s.bounded("/rev/hardFactor", "/hard_multiplier", 0.5, 1.3, 1.2),
            lapse_factor: s.bounded("/lapse/mult", "/lapse_multiplier", 0., 1., 0.),
            interval_factor: s.bounded("/rev/ivlFct", "/interval_multiplier", 0.5, 2., 1.),
            max_interval: s.bounded("/rev/maxIvl", "/maximum_review_interval", 1, 36500, 36500),
            min_lapse: s.bounded("/lapse/minInt", "/minimum_lapse_interval", 1, 36500, 1),
            graduate_good: s.bounded("/new/ints/0", "/graduating_interval_good", 1, 36500, 1),
            graduate_easy: s.bounded("/new/ints/1", "/graduating_interval_easy", 1, 36500, 4),
            retention: s.bounded("/desiredRetention", "/desired_retention", 0.7, 0.99, 0.9),
            historical_retention: s.bounded(
                "/sm2Retention",
                "/historical_retention",
                0.7,
                0.97,
                0.9,
            ),
            parameters,
        })
    }
}

/// Learning and relearning retain their remaining-step count; relearning
/// additionally carries the review interval that follows the last step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct State {
    pub kind: i32,
    pub remaining: u32,
    pub interval: u32,
    pub ease: f32,
}

#[derive(Debug)]
pub(super) struct Transition {
    pub state: State,
    pub seconds: i64,
    pub memory: MemoryState,
}

/// Draw one stable quantile for the card/repetition and use it for all four
/// buttons. Anki's fuzz window grows by 15%, 10%, and 5% in successive bands.
struct Fuzz {
    quantile: f32,
    max: u32,
}

impl Fuzz {
    fn days(&self, interval: f32, min: u32) -> u32 {
        let min = min.clamp(1, self.max);
        let interval = interval.clamp(min as f32, self.max as f32);
        let margin = if interval < 2.5 {
            0.
        } else {
            1. + (interval - 2.5).clamp(0., 4.5) * 0.15
                + (interval - 7.).clamp(0., 13.) * 0.10
                + (interval - 20.).max(0.) * 0.05
        };
        let low = ((interval - margin).round() as u32).max(min);
        let high = ((interval + margin).round() as u32).min(self.max);
        low + ((high - low + 1) as f32 * self.quantile) as u32
    }
}

impl State {
    fn review(self, days: u32, ease: f32) -> (Self, i64) {
        (
            Self {
                kind: 2,
                interval: days,
                remaining: 0,
                ease,
            },
            i64::from(days) * DAY,
        )
    }

    fn step(self, kind: i32, remaining: u32, seconds: i64) -> (Self, i64) {
        (
            Self {
                kind,
                remaining,
                ..self
            },
            seconds,
        )
    }
}

/// Return the learning delay and remaining count, or graduate. An edited
/// preset may have fewer steps than the remaining count stored on the card.
fn learning_step(steps: &[i64], remaining: u32, rating: Rating) -> Option<(u32, i64)> {
    let count = steps.len();
    let first = *steps.first()?;
    let index = count.saturating_sub(remaining as usize).min(count - 1);
    match rating {
        Rating::Again => Some((count as u32, first)),
        Rating::Hard => {
            let delay = if index == 0 {
                let average = match steps.get(1) {
                    Some(second) => (first + second) / 2,
                    None => first + (first / 2).min(DAY),
                };
                if average >= DAY {
                    ((average + DAY / 2) / DAY) * DAY
                } else {
                    average
                }
            } else {
                steps[index]
            };
            Some((remaining, delay))
        }
        Rating::Good => steps
            .get(index + 1)
            .map(|&delay| ((count - index - 1) as u32, delay)),
        Rating::Easy => None,
    }
}

fn graduation(p: &Preset, fsrs: Option<&NextStates>, fuzz: &Fuzz, rating: Rating) -> u32 {
    if let Some(s) = fsrs {
        let good = fuzz.days(s.good.interval.round(), 1);
        return match rating {
            Rating::Again => fuzz.days(s.again.interval.round(), 1),
            Rating::Hard => fuzz.days(s.hard.interval.round(), 1),
            Rating::Good => good,
            Rating::Easy => fuzz.days(s.easy.interval.round(), fuzz.days(s.good.interval, 1) + 1),
        };
    }
    let nominal = if rating == Rating::Easy {
        p.graduate_easy
    } else {
        p.graduate_good
    };
    fuzz.days(nominal as f32, 1)
}

fn lapse_days(p: &Preset, state: State, fsrs: Option<&NextStates>, fuzz: &Fuzz) -> u32 {
    match fsrs {
        Some(s) => s.again.interval.round().max(1.) as u32,
        None => fuzz.days(state.interval as f32 * p.lapse_factor, p.min_lapse),
    }
}

fn review_success(
    p: &Preset,
    state: State,
    fsrs: Option<&NextStates>,
    fuzz: &Fuzz,
    rating: Rating,
    days_late: i32,
) -> u32 {
    let old = state.interval as f32;
    let (hard, good, easy, min_hard, min_good, min_easy) = if let Some(s) = fsrs {
        let grow = |interval: f32| {
            if interval.round() > old {
                state.interval.saturating_add(1)
            } else {
                1
            }
        };
        (
            s.hard.interval,
            s.good.interval,
            s.easy.interval,
            grow(s.hard.interval),
            grow(s.good.interval),
            grow(s.easy.interval),
        )
    } else {
        let late = days_late.max(0) as f32;
        let hard = old * p.hard_factor;
        let good = (old + late * 0.5) * state.ease;
        let easy = (old + late) * state.ease * p.easy_bonus;
        let next = state.interval.saturating_add(1);
        (
            hard * p.interval_factor,
            good * p.interval_factor,
            easy * p.interval_factor,
            if p.hard_factor > 1. { next } else { 1 },
            next,
            next,
        )
    };
    let hard = fuzz.days(hard, min_hard);
    // With SM-2 Hard at or below 1.0, Anki floors Good against the
    // preceding review interval, even if fuzz sends Hard past that floor.
    let good_minimum = if fsrs.is_some() || p.hard_factor > 1. {
        min_good.max(hard + 1)
    } else {
        min_good
    };
    let good = fuzz.days(good, good_minimum);
    match rating {
        Rating::Hard => hard,
        Rating::Good => good,
        Rating::Easy => fuzz.days(easy, min_easy.max(good + 1)),
        Rating::Again => unreachable!("a lapse is handled before successful review"),
    }
}

/// Presets with trained short-term weights can use FSRS for intraday
/// scheduling after the last explicit step, or with an empty step list.
fn fsrs_step(p: &Preset, state: State, rating: Rating, fsrs: &NextStates) -> Option<(State, i64)> {
    if !matches!(p.parameters.get(17..19), Some([a,b]) if *a > 0. && *b > 0.) {
        return None;
    }
    let relearn = state.kind >= 2;
    let steps = if relearn { &p.relearn } else { &p.learn };
    if (!steps.is_empty() && !p.short_term_with_steps)
        || (state.kind == 2 && rating != Rating::Again)
    {
        return None;
    }
    let interval = match rating {
        Rating::Again => fsrs.again.interval,
        Rating::Hard => fsrs.hard.interval,
        Rating::Good => fsrs.good.interval,
        Rating::Easy => return None,
    };
    if interval >= 0.5 {
        return None;
    }
    let remaining = match rating {
        Rating::Again => 0,
        Rating::Good if relearn => 0,
        _ if state.kind == 0 => p.learn.len() as u32,
        _ => state.remaining,
    };
    let next = if relearn {
        State {
            interval: 1,
            ease: if state.kind == 2 {
                (state.ease - 0.2).max(1.3)
            } else {
                state.ease
            },
            ..state
        }
    } else {
        state
    };
    Some(next.step(
        if relearn { 3 } else { 1 },
        remaining,
        (interval * DAY as f32) as i64,
    ))
}

fn schedule(
    p: &Preset,
    state: State,
    rating: Rating,
    fsrs: Option<&NextStates>,
    fuzz: &Fuzz,
    days_late: i32,
) -> Result<(State, i64)> {
    let scheduled = match state.kind {
        0 | 1 => {
            let remaining = if state.kind == 0 {
                p.learn.len() as u32
            } else {
                state.remaining
            };
            match learning_step(&p.learn, remaining, rating) {
                Some((left, seconds)) => state.step(1, left, seconds),
                None => state.review(graduation(p, fsrs, fuzz, rating), p.initial_ease),
            }
        }
        2 if rating == Rating::Again => {
            let interval = lapse_days(p, state, fsrs, fuzz);
            let ease = (state.ease - 0.2).max(1.3);
            let review = State {
                interval,
                ease,
                ..state
            };
            match p.relearn.first() {
                Some(&seconds) => review.step(3, p.relearn.len() as u32, seconds),
                None => review.review(interval, ease),
            }
        }
        2 => {
            let days = review_success(p, state, fsrs, fuzz, rating, days_late);
            let ease = match rating {
                Rating::Hard => (state.ease - 0.15).max(1.3),
                Rating::Easy => state.ease + 0.15,
                _ => state.ease,
            };
            state.review(days, ease)
        }
        3 => match learning_step(&p.relearn, state.remaining, rating) {
            Some((left, seconds)) => {
                let interval = if rating == Rating::Again {
                    lapse_days(p, state, fsrs, fuzz)
                } else {
                    state.interval
                };
                State { interval, ..state }.step(3, left, seconds)
            }
            None => {
                let days = if fsrs.is_some() {
                    graduation(p, fsrs, fuzz, rating)
                } else {
                    state
                        .interval
                        .saturating_add(u32::from(rating == Rating::Easy))
                };
                state.review(days, state.ease)
            }
        },
        other => anyhow::bail!("Unknown Anki card type {other}"),
    };
    if scheduled.0.kind == 2
        && let Some(step) = fsrs.and_then(|states| fsrs_step(p, state, rating, states))
    {
        return Ok(step);
    }
    Ok(scheduled)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn transition(
    preset: &Preset,
    state: State,
    row: &CardRow,
    rating: Rating,
    elapsed_days: u32,
    days_late: i32,
    fsrs_enabled: bool,
    seed: u64,
) -> Result<Transition> {
    let model = if fsrs_enabled {
        FSRS::new(&preset.parameters)?
    } else {
        FSRS::default()
    };
    let memory = match (state.kind, row.stability.zip(row.difficulty)) {
        (0, _) => None,
        (_, Some((stability, difficulty))) => Some(MemoryState {
            stability: stability as f32,
            difficulty: difficulty as f32,
        }),
        (2 | 3, _) if state.interval > 0 => Some(model.memory_state_from_sm2(
            state.ease,
            state.interval as f32,
            preset.historical_retention,
        )?),
        _ => None,
    };
    let states = next_memory(&model, preset, memory, elapsed_days, fsrs_enabled)?;
    let memory = match rating {
        Rating::Again => states.again.memory,
        Rating::Hard => states.hard.memory,
        Rating::Good => states.good.memory,
        Rating::Easy => states.easy.memory,
    };
    let fuzz = Fuzz {
        quantile: StdRng::seed_from_u64(seed).random::<f32>(),
        max: preset.max_interval,
    };
    let (state, seconds) = schedule(
        preset,
        state,
        rating,
        fsrs_enabled.then_some(&states),
        &fuzz,
        days_late,
    )?;
    Ok(Transition {
        state,
        seconds,
        memory,
    })
}

fn next_memory(
    model: &FSRS,
    preset: &Preset,
    memory: Option<MemoryState>,
    elapsed_days: u32,
    fsrs_enabled: bool,
) -> Result<NextStates> {
    let mut states = model.next_states(memory, preset.retention, elapsed_days)?;
    if fsrs_enabled
        && elapsed_days == 0
        && let Some(previous) = memory
    {
        // Anki 25.9 uses FSRS 5.1's same-day Hard update, which can lower
        // stability. The shared FSRS 6.6 model applies a floor to this rating.
        let w = fsrs::check_and_fill_parameters(&preset.parameters)?;
        let stability = previous.stability.clamp(0.001, 36500.);
        let change = (w[17].clamp(0., 2.) * (w[18].clamp(0., 2.) - 1.)).exp()
            * stability.powf(-w[19].clamp(0., 0.8));
        states.hard.memory.stability = (stability * change).clamp(0.001, 36500.);
        states.hard.interval =
            model.next_interval(Some(states.hard.memory.stability), preset.retention, 2);
    }
    Ok(states)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Rating::{Again, Easy, Good, Hard};

    const NEW: State = State {
        kind: 0,
        interval: 0,
        ease: 0.,
        remaining: 0,
    };
    const REVIEW: State = State {
        kind: 2,
        interval: 10,
        ease: 2.5,
        remaining: 0,
    };

    fn fuzz(p: &Preset, seed: u64) -> Fuzz {
        Fuzz {
            quantile: StdRng::seed_from_u64(seed).random::<f32>(),
            max: p.max_interval,
        }
    }

    #[test]
    fn both_storage_generations_preserve_fractional_steps_graduation_and_custom_fsrs() {
        let old = r#"{"new":{"delays":[0.5,6,43],"initialFactor":2700,"ints":[3,7,0]},"lapse":{"delays":[5,21]},"desiredRetention":0.93,"fsrsWeights":[2],"fsrsParams6":[3]}"#;
        let new = r#"{"learn_steps":[0.5,6,43],"initial_ease":2.7,"graduating_interval_good":3,"graduating_interval_easy":7,"relearn_steps":[5,21],"desired_retention":0.93,"fsrs_params_4":[2],"fsrs_params_6":[3]}"#;
        for p in [
            Preset::from_settings(old, false),
            Preset::from_settings(new, true),
        ] {
            let p = p.unwrap();
            assert_eq!(p.parameters, vec![3.]);
            assert_eq!(p.retention, 0.93);
            let f = fuzz(&p, 42);
            let next = |state, rating| schedule(&p, state, rating, None, &f, 0).unwrap();
            let (mut learn, delay) = next(NEW, Hard);
            assert_eq!((learn.kind, learn.remaining, delay), (1, 3, 195));
            (learn, _) = next(learn, Good);
            assert_eq!((learn.remaining, next(learn, Hard).1), (2, 360));
            let (last, delay) = next(learn, Good);
            assert_eq!((last.remaining, delay), (1, 2580));
            assert_eq!(next(last, Again).1, 30);
            let (review, delay) = next(last, Good);
            assert_eq!((review.kind, review.ease, delay), (2, 2.7, 2 * DAY));
            let (relearn, delay) = next(REVIEW, Again);
            assert_eq!((relearn.kind, relearn.remaining, delay), (3, 2, 300));
            assert_eq!(next(relearn, Hard).1, 780);
            let (last, delay) = next(relearn, Good);
            assert_eq!((last.remaining, delay), (1, 1260));
            assert_eq!(next(last, Good).1, DAY);
        }
    }

    #[test]
    fn review_fuzz_overdueness_and_repeat_lapse_follow_anki_25_9() {
        let p = Preset::from_settings(r#"{"lapse":{"mult":0.4}}"#, false).unwrap();
        let f = fuzz(&p, 42);
        let answers = |late| {
            [Again, Hard, Good, Easy].map(|r| schedule(&p, REVIEW, r, None, &f, late).unwrap().0)
        };
        let on_time = answers(0);
        assert_eq!(on_time.map(|s| s.interval), [3, 11, 22, 30]);
        assert_eq!(on_time.map(|s| s.ease), [2.3, 2.35, 2.5, 2.65]);
        assert_eq!(answers(4).map(|s| s.interval), [3, 11, 27, 42]);
        let (again, seconds) = schedule(&p, on_time[0], Again, None, &f, 0).unwrap();
        assert_eq!((again.interval, again.ease, seconds), (1, 2.3, 600));
        assert_eq!(schedule(&p, again, Easy, None, &f, 0).unwrap().1, 2 * DAY);
    }

    #[test]
    fn sm2_good_floor_uses_the_previous_interval_at_a_hard_multiplier_of_one() {
        let p = Preset::from_settings(r#"{"rev":{"hardFactor":1.0}}"#, false).unwrap();
        let f = Fuzz {
            quantile: 0.95,
            max: p.max_interval,
        };
        let state = State {
            interval: 3,
            ease: 1.3,
            ..REVIEW
        };
        let next = |rating| schedule(&p, state, rating, None, &f, 0).unwrap().0.interval;
        assert_eq!(next(Hard), 4);
        assert_eq!(next(Good), 5);
    }

    #[test]
    fn empty_steps_fsrs_and_graduation_cap() {
        let p = Preset::from_settings(r#"{"learn_steps":[],"relearn_steps":[],"maximum_review_interval":3,"graduating_interval_good":20}"#,true).unwrap();
        let f = fuzz(&p, 42);
        let states = FSRS::default().next_states(None, 0.99, 0).unwrap();
        let buttons = [Again, Hard, Good, Easy]
            .map(|r| schedule(&p, NEW, r, Some(&states), &f, 0).unwrap().0);
        assert_eq!(buttons.map(|s| s.kind), [2, 2, 2, 2]);
        assert_eq!(buttons.map(|s| s.interval), [1, 1, 1, 2]);
        assert_eq!(schedule(&p, NEW, Good, None, &f, 0).unwrap().1, 2 * DAY);
        assert_eq!(schedule(&p, REVIEW, Again, None, &f, 0).unwrap().0.kind, 2);
    }

    #[test]
    fn fsrs_review_and_graduation_have_distinct_fuzz_rounding() {
        let p = Preset::from_settings("{}", false).unwrap();
        let f = fuzz(&p, 42);
        let states = FSRS::default()
            .next_states(
                Some(MemoryState {
                    stability: 10.,
                    difficulty: 5.,
                }),
                0.9,
                10,
            )
            .unwrap();
        let buttons = [Again, Hard, Good, Easy].map(|r| {
            schedule(&p, REVIEW, r, Some(&states), &f, 0)
                .unwrap()
                .0
                .interval
        });
        assert_eq!(buttons, [1, 20, 29, 48]);
        let learning = State {
            kind: 1,
            remaining: 1,
            ..NEW
        };
        assert_eq!(
            schedule(&p, learning, Easy, Some(&states), &f, 0)
                .unwrap()
                .1,
            47 * DAY
        );
    }
    #[test]
    fn trained_fsrs_weights_can_schedule_intraday_after_the_last_explicit_step() {
        let mut p =
            Preset::from_settings(r#"{"learn_steps":[1],"relearn_steps":[1]}"#, true).unwrap();
        p.parameters = fsrs::DEFAULT_PARAMETERS.to_vec();
        p.parameters[..4].fill(0.2);
        p.parameters[17..20].fill(0.1);
        let model = FSRS::new(&p.parameters).unwrap();
        let f = fuzz(&p, 42);
        let states = next_memory(&model, &p, None, 0, true).unwrap();
        assert_eq!(
            schedule(&p, NEW, Good, Some(&states), &f, 0).unwrap().1,
            DAY
        );
        p.short_term_with_steps = true;
        let (step, seconds) = schedule(&p, NEW, Good, Some(&states), &f, 0).unwrap();
        assert_eq!((step.kind, step.remaining, seconds), (1, 1, 17280));
        assert_eq!(
            schedule(&p, NEW, Again, Some(&states), &f, 0).unwrap().1,
            60
        );
        let states = next_memory(
            &model,
            &p,
            Some(MemoryState {
                stability: 0.2,
                difficulty: 5.,
            }),
            0,
            true,
        )
        .unwrap();
        let relearn = State {
            kind: 3,
            remaining: 1,
            ..REVIEW
        };
        let (step, seconds) = schedule(&p, relearn, Good, Some(&states), &f, 0).unwrap();
        assert_eq!(
            (step.kind, step.remaining, step.interval, seconds),
            (3, 0, 1, 20501)
        );
        p.relearn.clear();
        let (step, seconds) = schedule(&p, relearn, Hard, Some(&states), &f, 0).unwrap();
        assert_eq!(
            (step.kind, step.remaining, step.interval, seconds),
            (3, 1, 1, 18550)
        );
        assert!((states.hard.memory.stability - 18550. / DAY as f32).abs() < 1. / DAY as f32);
        // A mature card's same-day Hard rating can lower its stability.
        let previous = MemoryState {
            stability: 10.,
            difficulty: 5.,
        };
        let standard = Preset::from_settings("{}", false).unwrap();
        let states = next_memory(&FSRS::default(), &standard, Some(previous), 0, true).unwrap();
        assert!((states.hard.memory.stability - 5.249071).abs() < 0.00001);
    }
}
