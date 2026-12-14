//! Optional local practice timer. It cannot dispatch game actions or change results.
use super::*;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeControl {
    #[default]
    Off,
    Quick,
    Standard,
    Long,
}
impl TimeControl {
    pub(super) fn next(self) -> Self {
        match self {
            Self::Off => Self::Quick,
            Self::Quick => Self::Standard,
            Self::Standard => Self::Long,
            Self::Long => Self::Off,
        }
    }
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Off => "offOption",
            Self::Quick => "clockQuick",
            Self::Standard => "clockStandard",
            Self::Long => "clockLong",
        }
    }
    fn budget(self) -> (Duration, Duration) {
        let (minutes, delay) = match self {
            Self::Off => (0, 0),
            Self::Quick => (3, 6),
            Self::Standard => (10, 12),
            Self::Long => (20, 12),
        };
        (
            Duration::from_secs(minutes * 60),
            Duration::from_secs(delay),
        )
    }
}
#[derive(Default)]
pub(super) struct PracticeClock {
    control: TimeControl,
    session: Option<Uuid>,
    turn: Option<(i32, usize, usize)>,
    spent: [Duration; 2],
    delay: Duration,
    started: Option<Instant>,
}

impl PracticeClock {
    fn settle(&mut self, now: Instant) {
        if let Some(start) = self.started.take()
            && let Some((_, _, side)) = self.turn
        {
            let time = now.saturating_duration_since(start);
            self.spent[side] += time.saturating_sub(self.delay);
            self.delay = self.delay.saturating_sub(time);
        }
    }

    pub(super) fn sync(
        &mut self,
        control: TimeControl,
        session: Option<&PlaySession>,
        running: bool,
        now: Instant,
    ) {
        self.settle(now);
        let Some(s) = session else { return };
        if control != self.control || self.session != Some(s.id) {
            *self = Self {
                control,
                session: Some(s.id),
                ..Self::default()
            };
        }
        if control == TimeControl::Off
            || s.paused
            || !s.is_human_turn()
            || !matches!(
                s.phase,
                PlayPhase::Roll | PlayPhase::Move | PlayPhase::DoubleResponse
            )
        {
            return;
        }
        let turn = (
            s.game_no,
            s.history.len(),
            s.position.player.clamp(0, 1) as usize,
        );
        if self.turn != Some(turn) {
            self.turn = Some(turn);
            self.delay = control.budget().1;
        }
        self.started = running.then_some(now);
    }

    pub(super) fn running(&self) -> bool {
        self.started.is_some()
    }

    pub(super) fn display(
        &self,
        now: Instant,
        names: [&str; 2],
        human: Option<usize>,
        locale: neondojo_i18n::Locale,
    ) -> Option<(String, bool)> {
        if self.control == TimeControl::Off {
            return None;
        }
        let elapsed = self
            .started
            .map_or(Duration::ZERO, |start| now.saturating_duration_since(start));
        let delay = self.delay.saturating_sub(elapsed);
        let mut overtime = false;
        let mut parts = Vec::new();
        for (i, name) in names.into_iter().enumerate() {
            if human.is_some_and(|h| h != i) {
                continue;
            }
            let active = self.turn.is_some_and(|(_, _, s)| s == i);
            let spent = self.spent[i]
                + if active {
                    elapsed.saturating_sub(self.delay)
                } else {
                    Duration::ZERO
                };
            let reserve = self.control.budget().0;
            let exceeded = spent >= reserve;
            overtime |= exceeded;
            let secs = if exceeded {
                (spent - reserve).as_secs()
            } else {
                (reserve - spent).as_secs_f64().ceil() as u64
            };
            let prefix = if exceeded { "+" } else { "" };
            let extra = if active && !delay.is_zero() {
                format!(" · {}s", delay.as_secs_f64().ceil() as u64)
            } else {
                String::new()
            };
            parts.push(format!(
                "{name}  {prefix}{:02}:{:02}{extra}",
                secs / 60,
                secs % 60
            ));
        }
        if overtime {
            parts.push(I18n::t(locale, "play", "overtime").into())
        }
        Some((parts.join("  ·  "), overtime))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delay_is_shared_across_roll_move_and_waits_and_overtime_only_warns() {
        let mut c = PracticeClock::default();
        let mut s = super::super::tests::make_session(PlayPhase::Roll, PlayMode::Competition);
        s.position.player = s.human_player;
        let now = Instant::now();
        let at = |seconds| now + Duration::from_secs(seconds);
        c.sync(TimeControl::Quick, Some(&s), true, now);
        c.sync(TimeControl::Quick, Some(&s), false, at(5));
        s.phase = PlayPhase::Move;
        c.sync(TimeControl::Quick, Some(&s), true, at(25));
        c.sync(TimeControl::Quick, Some(&s), false, at(30));
        assert_eq!(c.spent[s.human_player as usize], Duration::from_secs(4));
        c.sync(TimeControl::Quick, Some(&s), true, at(40));
        let (text, warning) = c
            .display(at(220), ["A", "B"], None, neondojo_i18n::Locale::En)
            .unwrap();
        assert!(warning && text.contains("+00:04"));
    }
}
