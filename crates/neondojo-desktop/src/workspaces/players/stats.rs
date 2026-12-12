//! Stats tab of a player profile.
//!
//! Shows the record and win rate, the PR over time, loss rates and results by
//! match length, the most frequent opponents, the rolls of the player and
//! their opponents, and the luck of those rolls per match. Luck is calculated
//! in small batches while the tab is open and stored per match.

use super::insight_charts::{nice_max, roll_shares, signed_bars};
use super::insight_common::{
    PlayerDetailEvent, StatsFilter, card, figure, filter_bar, note, rate_text, t,
};
use super::rating_trend::PlayerRatingTrendView;
use super::summary::rating_histories_by_profile;
use crate::i18n::{current_locale, format_domain_error};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::tokio_bridge::{spawn_facade_read, spawn_facade_write};
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::table::{
    self,
    ColumnWidth::{Fill, Fixed},
};
use gpui_kit::{
    AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Task, TestSupportExt,
    Window, base::StyledExt, component::radio::RadioGroup, div, prelude::FluentBuilder, px,
};
use neondojo::databases::MatchDate;
use neondojo::player_directory::PlayerRatingPoint;
use neondojo::player_insights::{
    DicePhase, InsightPlayer, MatchOutcome, PlayerStats, ROLLS, RollCounts, luck::LuckProgress,
};
use neondojo_i18n::{
    I18n, Locale, Param, format_decimal, format_equity, format_int, format_percent,
};

/// Matches whose luck one request calculates.
const LUCK_BATCH: usize = 10;
/// Expected pips of a roll: 49/6, and 7 for an opening roll, which is never a double.
const EXPECTED_PIPS: f64 = 49.0 / 6.0;
const EXPECTED_OPENING_PIPS: f64 = 7.0;
const DICE_PHASES: [DicePhase; 3] = [DicePhase::Opening, DicePhase::Contact, DicePhase::Race];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LuckState {
    Idle,
    Running,
    Stopped,
    Failed,
}

pub struct PlayerStatsView {
    player: InsightPlayer,
    filter: StatsFilter,
    history: Vec<PlayerRatingPoint>,
    trend_views: Vec<Entity<PlayerRatingTrendView>>,
    stats: Option<PlayerStats>,
    loading: bool,
    error: Option<SharedString>,
    dice_phase: DicePhase,
    luck: LuckState,
    luck_error: Option<SharedString>,
    _load_task: Option<Task<()>>,
    _luck_task: Option<Task<()>>,
}

impl EventEmitter<PlayerDetailEvent> for PlayerStatsView {}

impl PlayerStatsView {
    pub fn new(
        player: InsightPlayer,
        history: Vec<PlayerRatingPoint>,
        filter: StatsFilter,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            player,
            filter,
            history,
            trend_views: Vec::new(),
            stats: None,
            loading: false,
            error: None,
            dice_phase: DicePhase::Contact,
            luck: LuckState::Idle,
            luck_error: None,
            _load_task: None,
            _luck_task: None,
        };
        view.rebuild_trends(cx);
        view.load(cx);
        view
    }

    pub fn player(&self) -> InsightPlayer {
        self.player
    }

    /// Replaces the rating history after the profile changed.
    pub fn set_history(&mut self, history: Vec<PlayerRatingPoint>, cx: &mut Context<Self>) {
        self.history = history;
        self.rebuild_trends(cx);
        cx.notify();
    }

    fn set_filter(&mut self, filter: StatsFilter, cx: &mut Context<Self>) {
        if self.filter == filter {
            return;
        }
        self.filter = filter;
        if self.luck == LuckState::Running {
            self.luck = LuckState::Idle;
            self._luck_task = None;
        }
        self.rebuild_trends(cx);
        self.load(cx);
        cx.emit(PlayerDetailEvent::FilterChanged(filter));
    }

    /// PR charts of the rated matches in the period; the rating history
    /// holds rated matches only, so the learning-aid filter changes nothing.
    fn rebuild_trends(&mut self, cx: &mut Context<Self>) {
        let since = self.filter.since().map(MatchDate::from);
        let points: Vec<_> = self
            .history
            .iter()
            .filter(|point| since.is_none_or(|since| point.date >= since))
            .cloned()
            .collect();
        self.trend_views = rating_histories_by_profile(&points)
            .into_iter()
            .enumerate()
            .map(|(index, (profile, points))| {
                cx.new(|cx| {
                    PlayerRatingTrendView::new(
                        format!("player-stats-trend-{index}-{profile}"),
                        profile,
                        points,
                        cx,
                    )
                })
            })
            .collect();
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let query = self.filter.query(self.player);
        let locale = current_locale(cx);
        let Some(task) = spawn_facade_read(cx, move |facade| async move {
            facade.get_player_stats(query).await
        }) else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();
        self._load_task = Some(cx.spawn(async move |this, cx| {
            let Ok(result) = task.await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                view.loading = false;
                match result {
                    Ok(stats) => {
                        let pending = stats.luck.pending > 0;
                        view.stats = Some(stats);
                        if pending && view.luck == LuckState::Idle {
                            view.calculate_luck(cx);
                        }
                    }
                    Err(error) => view.error = Some(format_domain_error(locale, &error).into()),
                }
                cx.notify();
            });
        }));
    }

    fn calculate_luck(&mut self, cx: &mut Context<Self>) {
        let query = self.filter.query(self.player);
        let locale = current_locale(cx);
        let Some(task) = spawn_facade_write(cx, move |facade| async move {
            facade.calculate_player_luck(query, LUCK_BATCH).await
        }) else {
            return;
        };
        self.luck = LuckState::Running;
        self.luck_error = None;
        cx.notify();
        self._luck_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                if view.luck != LuckState::Running {
                    return;
                }
                match result {
                    Ok(Ok(LuckProgress { pending, .. })) => {
                        view.luck = LuckState::Idle;
                        if let Some(stats) = &mut view.stats {
                            stats.luck.pending = pending;
                        }
                        // Reloading continues with the next batch while matches are pending.
                        view.load(cx);
                    }
                    Ok(Err(error)) => {
                        view.luck = LuckState::Failed;
                        view.luck_error = Some(format_domain_error(locale, &error).into());
                    }
                    Err(error) => {
                        view.luck = LuckState::Failed;
                        view.luck_error = Some(error.to_string().into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn stop_luck(&mut self, cx: &mut Context<Self>) {
        self.luck = LuckState::Stopped;
        self._luck_task = None;
        cx.notify();
    }

    fn resume_luck(&mut self, cx: &mut Context<Self>) {
        self.luck = LuckState::Idle;
        self.calculate_luck(cx);
    }

    fn render_summary(
        &self,
        stats: &PlayerStats,
        locale: Locale,
        p: NeonPalette,
    ) -> impl IntoElement {
        let record = &stats.record;
        let openings = stats.dice.opening_rolls_won + stats.dice.opening_rolls_lost;
        div()
            .h_flex()
            .flex_wrap()
            .gap(px(8.0))
            .child(figure(
                I18n::t(locale, "player-directory", "matches"),
                format_int(locale, record.matches as i64),
                p.text,
                p,
            ))
            .child(figure(
                t(locale, "wonLost"),
                format!("{}–{}", record.wins, record.losses),
                p.text,
                p,
            ))
            .child(figure(
                t(locale, "winRate"),
                record
                    .win_rate()
                    .map_or_else(|| "—".to_owned(), |rate| format_percent(locale, rate, 0)),
                p.accent,
                p,
            ))
            .child(figure(
                t(locale, "openingRollsWon"),
                if openings > 0 {
                    format_percent(
                        locale,
                        stats.dice.opening_rolls_won as f64 / openings as f64,
                        0,
                    )
                } else {
                    "—".to_owned()
                },
                p.text,
                p,
            ))
    }

    fn render_lengths(
        &self,
        stats: &PlayerStats,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let section = card(t(locale, "byLength"), p).child(note(t(locale, "byLengthHint"), p));
        if stats.lengths.is_empty() {
            return section.child(note(t(locale, "noMatches"), p));
        }
        let layout = table::Layout::new("player-stats-lengths", cx);
        let columns = layout.columns([
            (Fill(90.), t(locale, "length")),
            (Fixed(72.), I18n::t(locale, "player-directory", "matches")),
            (Fixed(80.), t(locale, "wonLost")),
            (Fixed(72.), t(locale, "winRate")),
            (Fixed(96.), t(locale, "lossRate")),
            (Fixed(96.), t(locale, "checkerRate")),
            (Fixed(96.), t(locale, "cubeRate")),
        ]);
        let cell = table::cells(&columns);
        let mut tbl = table::sized(
            "player-stats-lengths",
            p,
            columns.map(|(width, _)| width),
            6.,
        )
        .accessibility_label(t(locale, "byLength"))
        .column_count(columns.len())
        .row_count(stats.lengths.len() + 1)
        .child(layout.text_header("player-stats-lengths-header", p, &columns));
        for (index, length) in stats.lengths.iter().enumerate() {
            let name = if length.match_length == 0 {
                I18n::t(locale, "app", "common.moneyGame").to_owned()
            } else {
                I18n::format_points(locale, i64::from(length.match_length))
            };
            tbl = tbl.child(
                table::row(
                    SharedString::from(format!("player-stats-length-{}", length.match_length)),
                    index + 2,
                    p,
                )
                .child(cell(1).text_color(p.text).child(name))
                .child(cell(2).child(format_int(locale, length.record.matches as i64)))
                .child(cell(3).child(format!("{}–{}", length.record.wins, length.record.losses)))
                .child(
                    cell(4).child(
                        length
                            .record
                            .win_rate()
                            .map_or_else(|| "—".to_owned(), |rate| format_percent(locale, rate, 0)),
                    ),
                )
                .child(
                    cell(5)
                        .text_color(p.accent)
                        .child(rate_text(locale, length.median_rate)),
                )
                .child(cell(6).child(rate_text(locale, length.median_checker_rate)))
                .child(cell(7).child(rate_text(locale, length.median_cube_rate))),
            );
        }
        section.child(table::scroll("player-stats-lengths-scroll", tbl))
    }

    fn render_rivals(
        &self,
        stats: &PlayerStats,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let section = card(t(locale, "rivals"), p).child(note(t(locale, "rivalsHint"), p));
        if stats.rivals.is_empty() {
            return section.child(note(t(locale, "noRivals"), p));
        }
        let layout = table::Layout::new("player-stats-rivals", cx);
        let columns = layout.columns([
            (Fill(120.), I18n::t(locale, "position-browser", "opponent")),
            (Fixed(72.), I18n::t(locale, "player-directory", "matches")),
            (Fixed(80.), t(locale, "wonLost")),
            (Fixed(72.), t(locale, "winRate")),
            (Fixed(96.), t(locale, "ownRate")),
            (Fixed(96.), t(locale, "theirRate")),
            (Fixed(110.), t(locale, "recent")),
        ]);
        let cell = table::cells(&columns);
        let mut tbl = table::sized(
            "player-stats-rivals",
            p,
            columns.map(|(width, _)| width),
            6.,
        )
        .accessibility_label(t(locale, "rivals"))
        .column_count(columns.len())
        .row_count(stats.rivals.len() + 1)
        .child(layout.text_header("player-stats-rivals-header", p, &columns));
        let entity = cx.entity().downgrade();
        for (index, rival) in stats.rivals.iter().enumerate() {
            let recent = div()
                .h_flex()
                .gap(px(3.0))
                .children(rival.recent.iter().map(|outcome| {
                    let (key, color) = match outcome {
                        MatchOutcome::Win => ("winShort", p.success_text),
                        MatchOutcome::Loss => ("lossShort", p.bad_text),
                        MatchOutcome::Undecided => ("undecidedShort", p.muted),
                    };
                    div()
                        .text_meta()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color)
                        .child(t(locale, key))
                }));
            let mut row = table::row(
                SharedString::from(format!("player-stats-rival-{index}")),
                index + 2,
                p,
            );
            let name = cell(1).font_weight(FontWeight::MEDIUM);
            let name = if let Some(profile_id) = rival.profile_id {
                let entity = entity.clone();
                row = table::activatable(row, p)
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.surface_alt))
                    .on_click(move |_, _, cx| {
                        let _ = entity.update(cx, |_, cx| {
                            cx.emit(PlayerDetailEvent::OpenPlayer(profile_id));
                        });
                    });
                name.text_color(p.accent)
            } else {
                name.text_color(p.text)
            };
            tbl = tbl.child(
                row.child(name.child(rival.name.clone()))
                    .child(cell(2).child(format_int(locale, rival.record.matches as i64)))
                    .child(cell(3).child(format!("{}–{}", rival.record.wins, rival.record.losses)))
                    .child(
                        cell(4).child(rival.record.win_rate().map_or_else(
                            || "—".to_owned(),
                            |rate| format_percent(locale, rate, 0),
                        )),
                    )
                    .child(
                        cell(5)
                            .text_color(p.accent)
                            .child(rate_text(locale, rival.rate)),
                    )
                    .child(cell(6).child(rate_text(locale, rival.opponent_rate)))
                    .child(cell(7).child(recent)),
            );
        }
        section.child(table::scroll("player-stats-rivals-scroll", tbl))
    }

    fn render_dice(
        &self,
        stats: &PlayerStats,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let phase = stats
            .dice
            .phases
            .iter()
            .find(|entry| entry.phase == self.dice_phase);
        let entity = cx.entity().downgrade();
        let radios = RadioGroup::horizontal("player-stats-dice-phase")
            .flex_none()
            .selected_index(
                DICE_PHASES
                    .iter()
                    .position(|&phase| phase == self.dice_phase),
            )
            .children(DICE_PHASES.iter().map(|phase| {
                t(
                    locale,
                    match phase {
                        DicePhase::Opening => "phaseOpening",
                        DicePhase::Contact => "phaseContact",
                        DicePhase::Race => "phaseRace",
                    },
                )
            }))
            .on_change(move |&index, _, cx| {
                let _ = entity.update(cx, |view, cx| {
                    view.dice_phase = DICE_PHASES[index];
                    cx.notify();
                });
            });
        let opening = self.dice_phase == DicePhase::Opening;
        let expected_pips = if opening {
            EXPECTED_OPENING_PIPS
        } else {
            EXPECTED_PIPS
        };
        let pips = |counts: Option<&RollCounts>| {
            counts.and_then(RollCounts::average_pips).map_or_else(
                || "—".to_owned(),
                |value| format_decimal(locale, value, 2, 2),
            )
        };
        let shares = |counts: Option<&RollCounts>| -> Vec<f64> {
            let total = counts.map_or(0, RollCounts::rolls);
            (0..ROLLS.len())
                .map(|index| {
                    counts.map_or(0.0, |counts| {
                        if total == 0 {
                            0.0
                        } else {
                            counts.counts[index] as f64 / total as f64
                        }
                    })
                })
                .collect()
        };
        let expected: Vec<f64> = ROLLS
            .iter()
            .map(|[low, high]| match (opening, low == high) {
                (true, true) => 0.0,
                (true, false) => 2.0 / 30.0,
                (false, true) => 1.0 / 36.0,
                (false, false) => 2.0 / 36.0,
            })
            .collect();
        let own = phase.map(|entry| &entry.own);
        let opponent = phase.map(|entry| &entry.opponent);
        let labels: Vec<String> = ROLLS
            .iter()
            .map(|[low, high]| format!("{high}{low}"))
            .collect();
        let rolls = own.map_or(0, RollCounts::rolls) + opponent.map_or(0, RollCounts::rolls);
        let legend = |label: &'static str, color| {
            div()
                .h_flex()
                .items_center()
                .gap(px(6.0))
                .child(div().w(px(10.0)).h(px(10.0)).rounded(px(2.0)).bg(color))
                .child(div().text_meta().text_color(p.muted).child(label))
        };
        card(t(locale, "dice"), p)
            .child(radios)
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(figure(t(locale, "ownPips"), pips(own), p.accent, p))
                    .child(figure(t(locale, "opponentPips"), pips(opponent), p.text, p))
                    .child(figure(
                        t(locale, "expectedPips"),
                        format_decimal(locale, expected_pips, 2, 2),
                        p.warning_text,
                        p,
                    ))
                    .child(figure(
                        t(locale, "rolls"),
                        format_int(locale, rolls as i64),
                        p.text,
                        p,
                    )),
            )
            .child(
                div()
                    .id("player-stats-roll-shares")
                    .test_support()
                    .role(gpui_kit::Role::Group)
                    .aria_label(t(locale, "rollShares"))
                    .child(roll_shares(
                        labels,
                        shares(own),
                        shares(opponent),
                        expected,
                        p,
                    )),
            )
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap(px(14.0))
                    .child(legend(t(locale, "legendOwn"), p.accent))
                    .child(legend(t(locale, "legendOpponents"), p.muted))
                    .child(legend(t(locale, "legendExpected"), p.warning_text)),
            )
            .child(note(t(locale, "diceHint"), p))
    }

    fn render_luck(
        &self,
        stats: &PlayerStats,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let luck = &stats.luck;
        let nets: Vec<f64> = luck.points.iter().map(|point| point.net()).collect();
        let average = (!nets.is_empty()).then(|| nets.iter().sum::<f64>() / nets.len() as f64);
        let own_average = (!luck.points.is_empty()).then(|| {
            luck.points.iter().map(|point| point.own).sum::<f64>() / luck.points.len() as f64
        });
        let skipped: usize = luck.points.iter().map(|point| point.skipped_rolls).sum();
        let peak = nets
            .iter()
            .fold(0.0_f64, |peak, value| peak.max(value.abs()));
        let max = nice_max(peak.max(average.map_or(0.0, f64::abs)));
        let entity = cx.entity().downgrade();
        let control = match self.luck {
            LuckState::Running => Some(
                ActionButton::new("player-stats-luck-stop")
                    .icon(ActionIconName::Close)
                    .label(t(locale, "stopLuck"))
                    .palette(p)
                    .on_click(move |_, _, cx| {
                        let _ = entity.update(cx, |view, cx| view.stop_luck(cx));
                    }),
            ),
            LuckState::Stopped | LuckState::Failed if luck.pending > 0 => Some(
                ActionButton::new("player-stats-luck-resume")
                    .icon(ActionIconName::Analysis)
                    .label(t(locale, "resumeLuck"))
                    .palette(p)
                    .on_click(move |_, _, cx| {
                        let _ = entity.update(cx, |view, cx| view.resume_luck(cx));
                    }),
            ),
            _ => None,
        };
        let progress = (luck.pending > 0).then(|| {
            I18n::format(
                locale,
                "player-insights",
                "luckProgress",
                &[
                    ("done", Param::from(luck.points.len() as i64)),
                    (
                        "total",
                        Param::from((luck.points.len() + luck.pending) as i64),
                    ),
                ],
            )
        });
        card(t(locale, "luck"), p)
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(figure(
                        t(locale, "netLuck"),
                        average
                            .map_or_else(|| "—".to_owned(), |value| format_equity(locale, value)),
                        match average {
                            Some(value) if value < 0.0 => p.bad_text,
                            Some(_) => p.success_text,
                            None => p.muted,
                        },
                        p,
                    ))
                    .child(figure(
                        t(locale, "ownLuck"),
                        own_average
                            .map_or_else(|| "—".to_owned(), |value| format_equity(locale, value)),
                        p.text,
                        p,
                    ))
                    .child(figure(
                        t(locale, "luckMatches"),
                        format_int(locale, luck.points.len() as i64),
                        p.text,
                        p,
                    ))
                    .children(control),
            )
            .when_some(progress, |this, text| {
                this.child(div().text_meta().text_color(p.info_text).child(text))
            })
            .when_some(self.luck_error.clone(), |this, error| {
                this.child(
                    StatusBanner::new("player-stats-luck-error", BannerKind::Error, error)
                        .palette(p),
                )
            })
            .when(!nets.is_empty(), |this| {
                this.child(
                    div()
                        .id("player-stats-luck-chart")
                        .test_support()
                        .role(gpui_kit::Role::Group)
                        .aria_label(t(locale, "luckChart"))
                        .child(signed_bars(
                            nets,
                            average,
                            [format_equity(locale, max), format_equity(locale, -max)],
                            p,
                        )),
                )
            })
            .when(luck.matches == 0, |this| {
                this.child(note(t(locale, "noLuck"), p))
            })
            .when(skipped > 0, |this| {
                this.child(note(
                    I18n::format(
                        locale,
                        "player-insights",
                        "skippedRolls",
                        &[("count", Param::from(skipped as i64))],
                    ),
                    p,
                ))
            })
            .child(note(t(locale, "luckHint"), p))
    }
}

impl Render for PlayerStatsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let entity = cx.entity().downgrade();
        let filters = filter_bar(
            "player-stats-period",
            self.filter,
            locale,
            p,
            move |filter, _, cx| {
                let _ = entity.update(cx, |view, cx| view.set_filter(filter, cx));
            },
        );
        let mut root = div()
            .id("player-stats")
            .test_support()
            .v_flex()
            .gap(px(14.0))
            .child(filters)
            .when_some(self.error.clone(), |this, error| {
                this.child(
                    StatusBanner::new("player-stats-error", BannerKind::Error, error).palette(p),
                )
            });
        if let Some(stats) = &self.stats {
            root = root.child(self.render_summary(stats, locale, p));
        }
        // The PR charts come from the profile's rating history, which is loaded already.
        root = if self.trend_views.is_empty() {
            root.child(
                card(I18n::t(locale, "player-directory", "prTrend"), p)
                    .child(note(t(locale, "noTrend"), p)),
            )
        } else {
            root.children(self.trend_views.iter().cloned())
        };
        let Some(stats) = &self.stats else {
            return root.child(note(
                if self.loading {
                    I18n::t(locale, "player-directory", "loading")
                } else {
                    t(locale, "noMatches")
                },
                p,
            ));
        };
        root.child(self.render_lengths(stats, locale, p, cx))
            .child(self.render_rivals(stats, locale, p, cx))
            .child(self.render_luck(stats, locale, p, cx))
            .child(self.render_dice(stats, locale, p, cx))
            .when(self.loading, |this| {
                this.child(div().text_meta().text_color(p.muted).child(I18n::t(
                    locale,
                    "player-directory",
                    "loading",
                )))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configure_app;
    use crate::local_state::LocalUiState;
    use gpui_kit::{WindowOptions, test::TestWindowExt};
    use neondojo::player_insights::{
        DicePhaseStats, DiceStats, LengthStats, LuckPoint, LuckStats, MatchRecord, RivalStats,
    };
    use std::sync::{Arc, Mutex};
    use uuid::Uuid;

    fn sample_stats(rival: Uuid) -> PlayerStats {
        let mut own = RollCounts::default();
        own.counts[1] = 3;
        own.pips = 9;
        let record = MatchRecord {
            matches: 3,
            wins: 2,
            losses: 1,
        };
        PlayerStats {
            record: record.clone(),
            lengths: vec![LengthStats {
                match_length: 7,
                record: record.clone(),
                analysed_matches: 2,
                median_rate: Some(6.4),
                median_checker_rate: Some(5.9),
                median_cube_rate: Some(8.0),
            }],
            rivals: vec![RivalStats {
                profile_id: Some(rival),
                name: "Rival".into(),
                record,
                rate: Some(6.4),
                opponent_rate: Some(7.1),
                recent: vec![MatchOutcome::Win, MatchOutcome::Loss],
            }],
            dice: DiceStats {
                phases: DICE_PHASES
                    .iter()
                    .map(|&phase| DicePhaseStats {
                        phase,
                        own: own.clone(),
                        opponent: own.clone(),
                    })
                    .collect(),
                opening_rolls_won: 4,
                opening_rolls_lost: 2,
            },
            luck: LuckStats {
                matches: 3,
                pending: 1,
                points: vec![LuckPoint {
                    match_id: Uuid::new_v4(),
                    played: "2026-03-01".into(),
                    match_length: 7,
                    games: 5,
                    own: 0.8,
                    opponent: 0.5,
                    skipped_rolls: 2,
                }],
                method: "test",
            },
        }
    }

    #[gpui_kit::test]
    fn stats_render_every_section_and_open_a_rival(cx: &mut gpui_kit::TestAppContext) {
        let rival = Uuid::new_v4();
        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|cx| {
                    PlayerStatsView::new(
                        InsightPlayer::Profile(Uuid::new_v4()),
                        Vec::new(),
                        StatsFilter::default(),
                        cx,
                    )
                })
            })
            .unwrap()
        });
        let opened = Arc::new(Mutex::new(Vec::new()));
        cx.update(|cx| {
            let opened = opened.clone();
            cx.subscribe(&view, move |_, event: &PlayerDetailEvent, _| {
                if let PlayerDetailEvent::OpenPlayer(id) = event {
                    opened.lock().unwrap().push(*id);
                }
            })
            .detach();
            view.update(cx, |view, cx| {
                view.stats = Some(sample_stats(rival));
                view.luck = LuckState::Stopped;
                cx.notify();
            });
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            for id in [
                "player-stats-lengths",
                "player-stats-rivals",
                "player-stats-roll-shares",
                "player-stats-luck-chart",
                "player-stats-luck-resume",
            ] {
                // Sections below the window are laid out but clipped.
                assert!(window.try_find(id).is_some(), "{id}");
            }
            window.click("player-stats-rival-0", cx);
        })
        .unwrap();
        assert_eq!(*opened.lock().unwrap(), [rival]);
    }
}
