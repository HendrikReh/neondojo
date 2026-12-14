//! Desktop-only presentation preferences. Game state and engine settings stay in the session.
use super::*;
use neondojo_i18n::Locale;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    Instant,
    Fast,
    #[default]
    Normal,
    Relaxed,
}

impl Pace {
    pub fn millis(self, bot: bool) -> u64 {
        match (self, bot) {
            (Self::Instant, _) => 0,
            (Self::Fast, false) => 100,
            (Self::Fast, true) | (Self::Normal, false) => 200,
            (Self::Normal, true) | (Self::Relaxed, false) => 325,
            (Self::Relaxed, true) => 450,
        }
    }
    fn next(self) -> Self {
        match self {
            Self::Instant => Self::Fast,
            Self::Fast => Self::Normal,
            Self::Normal => Self::Relaxed,
            Self::Relaxed => Self::Instant,
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Instant => "instant",
            Self::Fast => "fast",
            Self::Normal => "normal",
            Self::Relaxed => "relaxed",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    #[default]
    Classic,
    Compact,
    Focus,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Coaching {
    #[default]
    All,
    Checkers,
    Cube,
    Race,
}

impl Coaching {
    pub(super) fn includes(self, session: &PlaySession) -> bool {
        let Some(action) = session
            .pending_decision
            .as_ref()
            .and_then(|d| d.action.as_deref())
        else {
            return true;
        };
        match self {
            Self::All => true,
            Self::Checkers => matches!(action, "move" | "pass"),
            Self::Cube => matches!(action, "roll" | "double" | "take" | "drop"),
            Self::Race => neondojo::game_plan::classify(&board_array(&session.position.board))
                .is_ok_and(|plans| matches!(plans.white, neondojo::game_plan::GamePlan::PureRace)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayOptions {
    pub layout: Layout,
    pub human: Pace,
    pub bot: Pace,
    pub highlights: bool,
    pub coaching: Coaching,
    pub clock: super::clock::TimeControl,
}

#[derive(Clone, Copy)]
pub(super) enum Setting {
    Layout,
    Human,
    Bot,
    Highlights,
    Coaching,
    Clock,
}

impl PlayOptions {
    pub(super) fn cycle(&mut self, setting: Setting) {
        match setting {
            Setting::Layout => {
                self.layout = match self.layout {
                    Layout::Classic => Layout::Compact,
                    Layout::Compact => Layout::Focus,
                    Layout::Focus => Layout::Classic,
                }
            }
            Setting::Human => self.human = self.human.next(),
            Setting::Bot => self.bot = self.bot.next(),
            Setting::Highlights => self.highlights = !self.highlights,
            Setting::Coaching => {
                self.coaching = match self.coaching {
                    Coaching::All => Coaching::Checkers,
                    Coaching::Checkers => Coaching::Cube,
                    Coaching::Cube => Coaching::Race,
                    Coaching::Race => Coaching::All,
                }
            }
            Setting::Clock => self.clock = self.clock.next(),
        }
    }
    fn label(self, setting: Setting, locale: Locale) -> String {
        let (key, value) = match setting {
            Setting::Layout => (
                "layout",
                match self.layout {
                    Layout::Classic => "classic",
                    Layout::Compact => "compact",
                    Layout::Focus => "focus",
                },
            ),
            Setting::Human => ("yourSpeed", self.human.key()),
            Setting::Bot => ("botSpeed", self.bot.key()),
            Setting::Highlights => (
                "highlight",
                if self.highlights { "on" } else { "offOption" },
            ),
            Setting::Coaching => (
                "coachFocus",
                match self.coaching {
                    Coaching::All => "all",
                    Coaching::Checkers => "checkers",
                    Coaching::Cube => "cubeOnly",
                    Coaching::Race => "races",
                },
            ),
            Setting::Clock => ("clock", self.clock.key()),
        };
        format!(
            "{} · {}",
            I18n::t(locale, "play", key),
            I18n::t(locale, "play", value)
        )
    }
}

impl PlayWorkspace {
    pub(super) fn option_button(
        &self,
        id: &'static str,
        setting: Setting,
        palette: NeonPalette,
        cx: &mut Context<Self>,
    ) -> ActionButton {
        ActionButton::new(id)
            .label(self.options.label(setting, current_locale(cx)))
            .palette(palette)
            .disabled(self.is_ui_busy(cx))
            .on_click(cx.listener(move |ws, _: &ClickEvent, _, cx| {
                ws.options.cycle(setting);
                let options = ws.options;
                if options.layout == Layout::Focus && matches!(setting, Setting::Layout) {
                    ws.exit_history_review(cx);
                }
                update_local_ui_state(cx, |state| state.play_options = options);
                ws.animation_entity.update(cx, |anim, _| {
                    anim.set_human_speed(options.human.millis(false))
                });
                ws.push_stage_snapshot(cx);
                cx.notify();
            }))
    }

    pub(super) fn rematch(&mut self, swap: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if self.is_ui_busy(cx) {
            return;
        }
        let human = s.is_human_vs_human();
        let (name, opponent) = if swap && human {
            (
                s.player_name(1).to_owned(),
                Some(s.player_name(0).to_owned()),
            )
        } else {
            (s.human_name.clone(), s.opponent_name.clone())
        };
        let preset = s.engine.difficulty;
        let request = neondojo::play::CreatePlaySession {
            opponent: s.opponent,
            manual_dice: s.manual_dice,
            play_mode: Some(s.play_mode),
            tutor_threshold: Some(s.tutor_threshold),
            training_auto_analysis: Some(s.training_auto_analysis),
            human_player: if swap && !human {
                1 - s.human_player
            } else {
                s.human_player
            },
            match_length: s.match_length,
            human_name: Some(name),
            opponent_name: opponent,
            play_engine: (!human).then(|| s.engine.id.clone()),
            play_plies: (!human && preset.is_none()).then_some(s.engine.plies),
            play_top_two: (!human && preset.is_none()).then_some(s.engine.top_two),
            play_difficulty: if human { None } else { preset },
        };
        self.session_entity
            .update(cx, |se, cx| se.create_session(request, window, cx));
    }

    pub(super) fn rematch_buttons(
        &self,
        busy: bool,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = current_locale(cx);
        div()
            .h_flex()
            .flex_wrap()
            .gap(px(6.))
            .children(
                [
                    (false, "rematch", "play-rematch"),
                    (true, "swapColors", "play-swap-colors"),
                ]
                .into_iter()
                .map(|(swap, key, id)| {
                    ActionButton::new(id)
                        .label(I18n::t(locale, "play", key))
                        .disabled(busy)
                        .palette(p)
                        .on_click(
                            cx.listener(move |ws, _: &ClickEvent, win, cx| {
                                ws.rematch(swap, win, cx)
                            }),
                        )
                }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_preferences_default_to_classic_and_focus_categorizes_actions() {
        let options: PlayOptions = serde_json::from_str("{}").unwrap();
        assert_eq!(options.layout, Layout::Classic);
        assert_eq!(options.clock, clock::TimeControl::Off);
        let mut s = super::super::tests::make_session(PlayPhase::Move, PlayMode::Coach);
        for action in ["move", "pass", "roll", "double", "take", "drop"] {
            s.pending_decision = Some(super::super::tests::make_pending_decision(
                action, true, "bad",
            ));
            assert!(Coaching::All.includes(&s));
            assert_eq!(
                Coaching::Checkers.includes(&s),
                matches!(action, "move" | "pass")
            );
            assert_ne!(Coaching::Cube.includes(&s), Coaching::Checkers.includes(&s));
            assert!(!Coaching::Race.includes(&s));
        }
        let mut race = vec![0; 26];
        race[6] = 15;
        race[19] = -15;
        s.position.board = race;
        assert!(Coaching::Race.includes(&s));
    }
}
