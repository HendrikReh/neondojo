//! Player Stats. The scoped match selection drives the record, trends, analysis
//! actions, rivals, and dice. Career PR uses the complete active profile history.

use super::insight_charts::{
    LuckBarStyle, RollShareItem, SignedBarPoint, SignedBarsConfig, roll_shares, signed_bars,
};
use super::insight_common::{
    DicePhaseFilter, FilterBarOptions, LuckChartMode, PlayerDetailEvent, PlayersPrefUpdate,
    StatsFilter, card_with_header, figure, figure_with_subtext, filter_bar, info_icon_tooltip,
    legend_dot, note, rate_text, t,
};
use super::rating_trend::{
    PlayerRatingTrendView, RATING_WINDOW, RatingPointContext, RatingTrendEvent,
};
use super::summary::{PlayerSelection, rating_histories_by_profile};
use crate::i18n::{current_locale, format_domain_error};
use crate::local_state::LocalUiState;
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::tokio_bridge::{spawn_facade_read, spawn_facade_write};
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::table::{
    self,
    ColumnWidth::{Fill, Fixed},
    SortKey,
};
use gpui_kit::{
    AppContext, Context, Entity, EventEmitter, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, TestSupportExt, Window,
    base::StyledExt,
    component::{radio::RadioGroup, tooltip::Tooltip},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::databases::Database;
use neondojo::player_directory::PlayerRatingPoint;
use neondojo::player_insights::{
    DicePhase, InsightPlayer, MatchOutcome, PlayerStats, ROLLS, RollCounts, luck::LuckProgress,
    roll_pips,
};
use neondojo_i18n::{
    I18n, Locale, Param, format_decimal, format_equity, format_int, format_percent, format_pr,
    format_signed_decimal,
};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use uuid::Uuid;

/// Matches whose luck one request calculates.
const LUCK_BATCH: usize = 10;
/// Expected pips of a roll: 49/6, and 7 for an opening roll, which is never a double.
const EXPECTED_PIPS: f64 = 49.0 / 6.0;
const EXPECTED_OPENING_PIPS: f64 = 7.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LuckState {
    Idle,
    Running,
    Stopped,
    Failed,
}

/// Computed on profile and report changes, outside the render path.
#[derive(Clone, Debug, Default, serde::Serialize)]
struct Form {
    profile: Option<String>,
    recent: Option<f64>,
    #[serde(rename = "previous_ten_delta")]
    previous: Option<f64>,
    career: Option<f64>,
    spread: Option<f64>,
    #[serde(rename = "rated_matches")]
    rated: usize,
}

impl Form {
    fn new(points: &[PlayerRatingPoint], history: &[PlayerRatingPoint]) -> Self {
        let profile = points.first().map(|pt| &pt.profile);
        let career = profile.and_then(|name| {
            let mut n = 0;
            let mut total = 0.;
            for pt in history.iter().filter(|pt| &pt.profile == name) {
                n += pt.decisions.max(0);
                total += pt.value * pt.decisions.max(0) as f64;
            }
            (n > 0).then(|| total / n as f64)
        });
        Self {
            profile: profile.cloned(),
            recent: weighted_pr(&points[points.len().saturating_sub(RATING_WINDOW)..]),
            previous: previous_ten_delta(points),
            career,
            spread: pr_spread(points),
            rated: points
                .iter()
                .map(|p| p.match_id)
                .collect::<HashSet<_>>()
                .len(),
        }
    }
}

/// Decision-weighted mean PR over `points` (plain mean if decisions sum to `<= 0`).
fn weighted_pr(points: &[PlayerRatingPoint]) -> Option<f64> {
    if points.is_empty() {
        return None;
    }
    let total_decisions: i64 = points.iter().map(|pt| pt.decisions.max(0)).sum();
    if total_decisions > 0 {
        let weighted: f64 = points
            .iter()
            .map(|pt| pt.value * (pt.decisions.max(0) as f64))
            .sum();
        Some(weighted / total_decisions as f64)
    } else {
        let sum: f64 = points.iter().map(|pt| pt.value).sum();
        Some(sum / points.len() as f64)
    }
}

fn previous_ten_delta(points: &[PlayerRatingPoint]) -> Option<f64> {
    let split = points.len().checked_sub(RATING_WINDOW)?;
    let start = split.checked_sub(RATING_WINDOW)?;
    Some(weighted_pr(&points[split..])? - weighted_pr(&points[start..split])?)
}

/// Descriptive population standard deviation of per-match PR within the selection.
fn pr_spread(points: &[PlayerRatingPoint]) -> Option<f64> {
    if points.len() < 2 {
        return None;
    }
    let n = points.len() as f64;
    let mean = points.iter().map(|pt| pt.value).sum::<f64>() / n;
    Some(
        (points
            .iter()
            .map(|pt| (pt.value - mean).powi(2))
            .sum::<f64>()
            / n)
            .sqrt(),
    )
}

/// Sample mean, doubles share, and sample variance of roll pips from [`RollCounts`].
fn roll_pip_stats(counts: &RollCounts) -> (usize, Option<f64>, Option<f64>, Option<f64>) {
    let total = counts.rolls();
    if total == 0 {
        return (0, None, None, None);
    }
    let mean = counts.pips as f64 / total as f64;
    let mut doubles = 0usize;
    let mut sq_diff = 0.0_f64;
    for (idx, &c) in counts.counts.iter().enumerate() {
        if c == 0 {
            continue;
        }
        let [low, high] = ROLLS[idx];
        if low == high {
            doubles += c;
        }
        let pips = f64::from(roll_pips(low, high));
        sq_diff += (c as f64) * (pips - mean).powi(2);
    }
    let variance = sq_diff / total as f64;
    (
        total,
        Some(mean),
        Some(doubles as f64 / total as f64),
        Some(variance),
    )
}

/// Sums two [`RollCounts`] structs.
fn sum_roll_counts(acc: &mut RollCounts, other: &RollCounts) {
    for (dst, &src) in acc.counts.iter_mut().zip(&other.counts) {
        *dst += src;
    }
    acc.pips += other.pips;
}

#[derive(serde::Serialize)]
pub(super) struct StatsSnapshot {
    #[serde(flatten)]
    report: PlayerStats,
    performance_rating: Form,
}

pub struct PlayerStatsView {
    scroll: gpui_kit::ScrollHandle,
    player: InsightPlayer,
    filter: StatsFilter,
    databases: Vec<Database>,
    active: bool,
    history: Vec<PlayerRatingPoint>,
    match_contexts: HashMap<Uuid, RatingPointContext>,
    trend_view: Option<(Entity<PlayerRatingTrendView>, Subscription)>,
    form: Form,
    stats: Option<PlayerStats>,
    all_rivals: bool,
    loading: bool,
    error: Option<SharedString>,
    dice_phase: DicePhaseFilter,
    luck_mode: LuckChartMode,
    luck: LuckState,
    luck_error: Option<SharedString>,
    _load_task: Option<Task<()>>,
    pub(super) report_query: Option<neondojo::player_insights::PlayerStatsQuery>,
    _luck_task: Option<Task<()>>,
    _luck_patch_task: Option<Task<()>>,
}

impl EventEmitter<PlayerDetailEvent> for PlayerStatsView {}

impl PlayerStatsView {
    pub fn new(
        player: InsightPlayer,
        history: Vec<PlayerRatingPoint>,
        filter: StatsFilter,
        databases: Vec<Database>,
        scroll: gpui_kit::ScrollHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        let (dice_phase, luck_mode) = cx.try_global::<LocalUiState>().map_or(
            (DicePhaseFilter::All, LuckChartMode::PerMatch),
            |state| {
                (
                    DicePhaseFilter::from_pref_str(&state.players.dice_phase),
                    LuckChartMode::from_pref_str(&state.players.luck_mode),
                )
            },
        );
        let mut view = Self {
            scroll,
            player,
            filter,
            databases,
            active: true,
            history,
            match_contexts: HashMap::new(),
            trend_view: None,
            form: Form::default(),
            stats: None,
            all_rivals: false,
            loading: false,
            error: None,
            dice_phase,
            luck_mode,
            luck: LuckState::Idle,
            luck_error: None,
            _load_task: None,
            report_query: None,
            _luck_task: None,
            _luck_patch_task: None,
        };
        view.rebuild_trend(cx);
        view.load(false, cx);
        view
    }

    pub(super) fn exportable(&self) -> Option<&PlayerStats> {
        if self.loading || self.error.is_some() {
            return None;
        }
        self.stats.as_ref()
    }

    pub(super) fn snapshot(&self) -> Option<StatsSnapshot> {
        Some(StatsSnapshot {
            report: self.exportable()?.clone(),
            performance_rating: self.form.clone(),
        })
    }

    pub fn player(&self) -> InsightPlayer {
        self.player
    }

    pub fn filter(&self) -> StatsFilter {
        self.filter
    }

    /// Replaces the rating history after the profile reloads.
    pub fn set_history(&mut self, history: Vec<PlayerRatingPoint>, cx: &mut Context<Self>) {
        self.history = history;
        self.rebuild_trend(cx);
        cx.notify();
    }

    /// Updates available library databases shown in the unified filter bar.
    pub fn set_databases(&mut self, databases: Vec<Database>, cx: &mut Context<Self>) {
        let changed = self.databases.len() != databases.len()
            || self
                .databases
                .iter()
                .zip(&databases)
                .any(|(a, b)| a.id != b.id || a.name != b.name);
        if changed {
            self.databases = databases;
            cx.notify();
        }
    }

    pub fn set_filter(&mut self, filter: StatsFilter, cx: &mut Context<Self>) {
        if self.filter == filter {
            return;
        }
        self.filter = filter;
        self.stats = None;
        self.cancel_luck_work();
        self.luck_error = None;
        self.form = Form::default();
        self.load(true, cx);
    }

    /// Pauses background luck calculation while the Stats tab or Players workspace
    /// is inactive, and resumes it when reactivated with pending matches.
    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.active == active {
            return;
        }
        self.active = active;
        if !active {
            self._luck_task = None;
            self._luck_patch_task = None;
            if self.luck == LuckState::Running {
                self.luck = LuckState::Idle;
                cx.notify();
            }
        } else if !self.loading
            && self.luck == LuckState::Idle
            && self.stats.as_ref().is_some_and(|s| s.luck.pending > 0)
        {
            self.calculate_luck(cx);
        }
    }

    /// Reloads player stats in place for the current filter.
    #[allow(dead_code)]
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.cancel_luck_work();
        self.load(false, cx);
    }

    /// Starts or resumes luck calculation on user request (e.g. from Insights).
    pub fn start_luck_calculation(&mut self, cx: &mut Context<Self>) {
        self.luck = LuckState::Idle;
        self.luck_error = None;
        if self.active {
            self.calculate_luck(cx);
        } else {
            cx.notify();
        }
    }

    fn cancel_luck_work(&mut self) {
        self._luck_task = None;
        self._luck_patch_task = None;
        if self.luck == LuckState::Running {
            self.luck = LuckState::Idle;
        }
    }

    fn on_user_filter_change(&mut self, filter: StatsFilter, cx: &mut Context<Self>) {
        if self.filter == filter {
            return;
        }
        self.set_filter(filter, cx);
        cx.emit(PlayerDetailEvent::FilterChanged(filter));
    }

    fn filtered_history(&self) -> Vec<PlayerRatingPoint> {
        let Some(stats) = &self.stats else {
            return Vec::new();
        };
        let ids: HashSet<_> = stats.selection.iter().map(|m| m.id).collect();
        self.history
            .iter()
            .filter(|point| ids.contains(&point.match_id))
            // A single rating still drives the summary even without a chart.
            .filter(|point| {
                self.filter.rating_profile.is_none_or(|selected| {
                    neondojo::player_insights::rating_profile_id(&point.profile) == selected
                })
            })
            .cloned()
            .collect()
    }

    /// Builds or updates the single multi-profile PR trend view for the current period.
    fn rebuild_trend(&mut self, cx: &mut Context<Self>) {
        let points = self.filtered_history();
        let mut profiles = rating_histories_by_profile(&points);
        // Order profiles descending by rated-match count so the largest is first and default.
        profiles.sort_by_key(|a| std::cmp::Reverse(a.1.len()));

        if profiles.is_empty() {
            self.trend_view = None;
            self.form = Form::new(&points[..points.len().min(1)], &self.history);
            return;
        }

        if let Some((trend, _)) = &self.trend_view {
            let contexts = self.match_contexts.clone();
            trend.update(cx, |view, cx| {
                view.set_profiles(profiles, cx);
                view.set_match_contexts(contexts, cx);
            });
        } else {
            let contexts = self.match_contexts.clone();
            let view = cx.new(|cx| {
                let mut trend =
                    PlayerRatingTrendView::from_profiles("player-stats-trend", profiles, cx);
                trend.set_match_contexts(contexts, cx);
                trend
            });
            let sub = cx.subscribe(
                &view,
                |stats, trend, event: &RatingTrendEvent, cx| match event {
                    RatingTrendEvent::ProfileChanged => {
                        stats.form = Form::new(trend.read(cx).points(), &stats.history);
                        cx.notify();
                    }
                    RatingTrendEvent::OpenMatch(match_id) => {
                        cx.emit(PlayerDetailEvent::OpenMatch(*match_id));
                    }
                },
            );
            self.trend_view = Some((view, sub));
        }
        self.form = Form::new(self.active_trend_points(cx), &self.history);
    }

    fn load(&mut self, debounce: bool, cx: &mut Context<Self>) {
        let mut query = self.filter.query(self.player);
        query.all_rivals = self.all_rivals;
        let locale = current_locale(cx);
        let Some(task) = spawn_facade_read(cx, move |facade| async move {
            if debounce {
                tokio::time::sleep(std::time::Duration::from_millis(110)).await;
            }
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
                        view.report_query = Some(query);
                        let pending = stats.luck.pending > 0;
                        view.match_contexts = stats
                            .selection
                            .iter()
                            .map(|m| {
                                (
                                    m.id,
                                    RatingPointContext {
                                        opponent_name: m.opponent.clone(),
                                        score_label: m.score.map(|[a, b]| format!("{a}–{b}")),
                                    },
                                )
                            })
                            .collect();
                        view.stats = Some(stats);
                        view.rebuild_trend(cx);
                        if view.active && pending && view.luck == LuckState::Idle {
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
        if !self.active {
            return;
        }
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
                if !view.active {
                    view.luck = LuckState::Idle;
                    cx.notify();
                    return;
                }
                match result {
                    Ok(Ok(LuckProgress {
                        calculated,
                        pending,
                    })) => {
                        view.luck = LuckState::Idle;
                        if let Some(stats) = &mut view.stats {
                            stats.luck.pending = pending;
                        }
                        // Quietly patch only luck + skill_vs_luck without reloading the full page.
                        view.patch_luck_only(calculated > 0 && pending > 0, cx);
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

    /// Quietly refreshes `stats.luck` and `stats.skill_vs_luck` after a luck batch
    /// finishes, avoiding full-page loading flicker.
    pub fn apply_luck(
        &mut self,
        filter: StatsFilter,
        luck: neondojo::player_insights::LuckStats,
        cx: &mut Context<Self>,
    ) {
        if self.filter == filter
            && let Some(stats) = &mut self.stats
        {
            stats.replace_luck(luck);
            cx.notify();
        }
    }

    fn patch_luck_only(&mut self, continue_next_batch: bool, cx: &mut Context<Self>) {
        let query = self.filter.query(self.player);
        let Some(task) = spawn_facade_read(cx, move |facade| async move {
            facade.get_player_luck(query).await
        }) else {
            return;
        };
        self._luck_patch_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                let fresh = match result {
                    Ok(Ok(luck)) => luck,
                    error => {
                        view.luck = LuckState::Failed;
                        view.luck_error = Some(match error {
                            Ok(Err(err)) => format_domain_error(current_locale(cx), &err).into(),
                            Err(err) => err.to_string().into(),
                            _ => unreachable!(),
                        });
                        cx.notify();
                        return;
                    }
                };
                let pending = fresh.pending;
                let done = fresh.points.len();
                let avg = (done > 0)
                    .then(|| fresh.points.iter().map(|p| p.net()).sum::<f64>() / done as f64);
                if let Some(stats) = &mut view.stats {
                    stats.replace_luck(fresh);
                }
                cx.emit(PlayerDetailEvent::LuckUpdated(
                    view.filter,
                    avg,
                    done,
                    pending,
                ));
                if continue_next_batch && view.active && pending > 0 && view.luck == LuckState::Idle
                {
                    view.calculate_luck(cx);
                }
                cx.notify();
            });
        }));
    }

    fn stop_luck(&mut self, cx: &mut Context<Self>) {
        self.luck = LuckState::Stopped;
        self._luck_task = None;
        self._luck_patch_task = None;
        cx.notify();
    }

    fn resume_luck(&mut self, cx: &mut Context<Self>) {
        self.luck = LuckState::Idle;
        self.calculate_luck(cx);
    }

    fn active_trend_points<'a>(&'a self, cx: &'a Context<Self>) -> &'a [PlayerRatingPoint] {
        self.trend_view
            .as_ref()
            .map_or(&[], |(trend, _)| trend.read(cx).points())
    }

    fn render_summary(
        &self,
        stats: &PlayerStats,
        locale: Locale,
        p: NeonPalette,
        _cx: &Context<Self>,
    ) -> impl IntoElement {
        let record = &stats.record;
        let Form {
            recent: last,
            previous,
            career,
            spread: sd,
            rated,
            ..
        } = self.form;
        let (form_val, form_sub, form_color) = (
            last.map_or_else(|| "—".to_owned(), |v| format_pr(locale, v)),
            previous
                .map(|delta| {
                    SharedString::from(format!(
                        "{} {}",
                        format_signed_decimal(locale, delta, 2, 2),
                        t(locale, "previousTen")
                    ))
                })
                .or_else(|| {
                    Some(
                        format!(
                            "{} {}",
                            (2 * RATING_WINDOW).saturating_sub(rated),
                            t(locale, "moreForComparison")
                        )
                        .into(),
                    )
                }),
            match previous {
                Some(v) if v < 0. => p.success_text,
                Some(v) if v > 0. => p.bad_text,
                _ => p.text,
            },
        );
        div()
            .id("player-stats-kpi-strip")
            .test_support()
            .h_flex()
            .flex_wrap()
            .items_stretch()
            .gap(px(8.0))
            .child(figure_with_subtext(
                t(locale, "lastTen"),
                form_val,
                form_sub,
                form_color,
                p,
            ))
            .child(figure_with_subtext(
                t(locale, "career"),
                career.map_or_else(|| "—".to_owned(), |v| format_pr(locale, v)),
                last.zip(career).map(|(r, c)| {
                    format!("Δ {}", format_signed_decimal(locale, r - c, 2, 2)).into()
                }),
                p.text,
                p,
            ))
            .child(figure(
                t(locale, "consistency"),
                sd.map_or_else(|| "—".to_owned(), |v| format_decimal(locale, v, 2, 2)),
                p.text,
                p,
            ))
            .child(figure(
                t(locale, "ratedCount"),
                format!("{rated} / {}", record.matches),
                p.text,
                p,
            ))
            .child(figure(
                t(locale, "analysedMatches"),
                format!("{} / {}", stats.analysis_sources.total(), record.matches),
                p.text,
                p,
            ))
            .child(figure_with_subtext(
                t(locale, "winRate"),
                record
                    .win_rate()
                    .map_or_else(|| "—".to_owned(), |rate| format_percent(locale, rate, 0)),
                Some(format!("{} {}–{}", t(locale, "wonLost"), record.wins, record.losses).into()),
                p.text,
                p,
            ))
    }

    fn render_trend_section(
        &self,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let unrated_count = self.stats.as_ref().map_or(0, |s| s.unrated.len());
        let trend = self.trend_view.as_ref().map(|(trend, _)| trend.clone());
        if let Some(chart) = &trend
            && unrated_count == 0
        {
            return chart.clone().into_any_element();
        }
        let entity = cx.entity().downgrade();
        div()
            .id("player-stats-trend-empty")
            .test_support()
            .h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .px(px(14.0))
            .py(px(10.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .shadow(p.card_shadow())
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_panel()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(I18n::t(locale, "player-directory", "prTrend")),
                    )
                    .when(trend.is_none(), |row| {
                        row.child(note(t(locale, "noTrend"), p))
                    }),
            )
            .when(unrated_count > 0, |this| {
                this.child(
                    ActionButton::new("player-stats-analyze-unrated")
                        .icon(ActionIconName::Analysis)
                        .label(I18n::format(
                            locale,
                            "player-insights",
                            "analysisSelection",
                            &[("count", Param::from(unrated_count as i64))],
                        ))
                        .palette(p)
                        .on_click(move |_, _, cx| {
                            let _ = entity.update(cx, |v, cx| {
                                if let Some(stats) = &v.stats {
                                    cx.emit(PlayerDetailEvent::AnalyzeUnrated(
                                        stats.unrated.clone(),
                                    ));
                                }
                            });
                        }),
                )
            })
            .when_some(trend, |row, chart| row.child(div().w_full().child(chart)))
            .into_any_element()
    }

    fn render_lengths(
        &self,
        stats: &PlayerStats,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let section = card_with_header(
            t(locale, "byLength"),
            info_icon_tooltip("player-stats-lengths-info", t(locale, "byLengthHint"), p),
            p,
        )
        .flex_1()
        .min_w(px(560.0));
        if stats.lengths.is_empty() {
            return section.child(note(t(locale, "noMatches"), p));
        }
        let layout = table::Layout::new("player-stats-lengths", cx);
        let columns = layout.columns([
            (Fill(88.), t(locale, "length")),
            (Fixed(62.), I18n::t(locale, "player-directory", "matches")),
            (Fixed(70.), t(locale, "analyzedColumn")),
            (Fixed(68.), t(locale, "wonLost")),
            (Fixed(62.), t(locale, "winRate")),
            (Fixed(68.), t(locale, "lossRate")),
            (Fixed(68.), t(locale, "checkerRate")),
            (Fixed(62.), t(locale, "cubeRate")),
        ]);
        let cell = table::cells(&columns);
        let rows = layout.sorted(stats.lengths.iter(), |len, col| match col {
            0 => SortKey::number(f64::from(len.match_length)),
            1 => SortKey::number(len.record.matches as f64),
            2 => SortKey::number(len.analysed_matches as f64),
            3 => SortKey::Pair(len.record.wins as i32, -(len.record.losses as i32)),
            4 => len
                .record
                .win_rate()
                .map_or(SortKey::Missing, SortKey::number),
            5 => len.median_rate.map_or(SortKey::Missing, SortKey::number),
            6 => len
                .median_checker_rate
                .map_or(SortKey::Missing, SortKey::number),
            7 => len
                .median_cube_rate
                .map_or(SortKey::Missing, SortKey::number),
            _ => SortKey::Missing,
        });
        let mut tbl = table::sized(
            "player-stats-lengths",
            p,
            columns.map(|(width, _)| width),
            6.,
        )
        .border_0()
        .shadow_none()
        .rounded(px(0.0))
        .bg(Hsla::transparent_black())
        .accessibility_label(t(locale, "byLength"))
        .column_count(columns.len())
        .row_count(rows.len() + 1)
        .child(layout.aligned_text_header(
            "player-stats-lengths-header",
            p,
            &columns,
            |i| i > 0,
        ));

        for (index, length) in rows.into_iter().enumerate() {
            let name = if length.match_length == 0 {
                I18n::t(locale, "app", "common.moneyGame").to_owned()
            } else {
                I18n::format_points(locale, i64::from(length.match_length))
            };
            let analysed_color = if length.analysed_matches > 0 {
                p.text
            } else {
                p.muted
            };
            let ent = cx.entity().downgrade();
            let points = length.match_length;
            tbl = tbl.child(
                table::activatable(
                    table::row(
                        SharedString::from(format!("player-stats-length-{}", length.match_length)),
                        index + 2,
                        p,
                    ),
                    p,
                )
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    let _ = ent.update(cx, |v, cx| {
                        let format = if points == 0 {
                            neondojo::player_insights::MatchFormatFilter::Money
                        } else if let Ok(n) = u16::try_from(points) {
                            neondojo::player_insights::MatchFormatFilter::ExactLength(n)
                        } else {
                            return;
                        };
                        v.on_user_filter_change(StatsFilter { format, ..v.filter }, cx);
                    });
                })
                .child(cell(1).text_color(p.accent).child(name))
                .child(
                    cell(2)
                        .tabular_nums()
                        .text_right()
                        .text_color(p.text)
                        .child(format_int(locale, length.record.matches as i64)),
                )
                .child(
                    cell(3)
                        .tabular_nums()
                        .text_right()
                        .text_color(analysed_color)
                        .child(format!(
                            "{}/{}",
                            length.analysed_matches, length.record.matches
                        )),
                )
                .child(
                    cell(4)
                        .tabular_nums()
                        .text_right()
                        .text_color(p.text)
                        .child(format!("{}–{}", length.record.wins, length.record.losses)),
                )
                .child(
                    cell(5)
                        .tabular_nums()
                        .text_right()
                        .text_color(p.text)
                        .child(length.record.win_rate().map_or_else(
                            || "—".to_owned(),
                            |rate| format_percent(locale, rate, 0),
                        )),
                )
                .child(
                    cell(6)
                        .tabular_nums()
                        .text_right()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(rate_text(locale, length.median_rate)),
                )
                .child(
                    cell(7)
                        .tabular_nums()
                        .text_right()
                        .text_color(p.muted)
                        .child(rate_text(locale, length.median_checker_rate)),
                )
                .child(
                    cell(8)
                        .tabular_nums()
                        .text_right()
                        .text_color(p.muted)
                        .child(rate_text(locale, length.median_cube_rate)),
                ),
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
        let section = card_with_header(
            t(locale, "rivals"),
            div()
                .h_flex()
                .items_center()
                .gap(px(4.))
                .when(
                    self.all_rivals || stats.rivals.len() >= neondojo::player_insights::MAX_RIVALS,
                    |row| {
                        let ent = cx.entity().downgrade();
                        row.child(
                            ActionButton::new("player-all-rivals")
                                .ghost()
                                .palette(p)
                                .label(t(
                                    locale,
                                    if self.all_rivals {
                                        "topRivals"
                                    } else {
                                        "allRivals"
                                    },
                                ))
                                .on_click(move |_, _, cx| {
                                    let _ = ent.update(cx, |v, cx| {
                                        v.all_rivals = !v.all_rivals;
                                        v.reload(cx);
                                    });
                                }),
                        )
                    },
                )
                .child(info_icon_tooltip(
                    "player-stats-rivals-info",
                    t(locale, "rivalsHint"),
                    p,
                )),
            p,
        )
        .flex_1()
        .min_w(px(560.0));
        if stats.rivals.is_empty() {
            return section.child(note(t(locale, "noRivals"), p));
        }
        let layout = table::Layout::new("player-stats-rivals", cx);
        let columns = layout.columns([
            (Fill(110.), I18n::t(locale, "position-browser", "opponent")),
            (Fixed(54.), I18n::t(locale, "player-directory", "matches")),
            (Fixed(56.), t(locale, "analyzedColumn")),
            (Fixed(60.), t(locale, "wonLost")),
            (Fixed(54.), t(locale, "winRate")),
            (Fixed(58.), t(locale, "ownRate")),
            (Fixed(64.), t(locale, "theirRate")),
            (Fixed(98.), t(locale, "recent")),
            (Fixed(62.), ""),
        ]);
        let cell = table::cells(&columns);
        let rows = layout.sorted(stats.rivals.iter(), |rival, col| match col {
            0 => SortKey::text(&rival.name),
            1 => SortKey::number(rival.record.matches as f64),
            2 => SortKey::number(rival.analysed_matches as f64),
            3 => SortKey::Pair(rival.record.wins as i32, -(rival.record.losses as i32)),
            4 => rival
                .record
                .win_rate()
                .map_or(SortKey::Missing, SortKey::number),
            5 => rival.rate.map_or(SortKey::Missing, SortKey::number),
            6 => rival
                .opponent_rate
                .map_or(SortKey::Missing, SortKey::number),
            _ => SortKey::Missing,
        });
        let header_row = table::header("player-stats-rivals-header", p).children(
            columns.iter().enumerate().map(|(index, (width, label))| {
                if index == 8 {
                    width.apply(layout.head_end(index, label, p))
                } else if matches!(index, 1..=6) {
                    width.apply(layout.heading_end(index, label, p))
                } else {
                    width.apply(layout.heading(index, label, p))
                }
            }),
        );
        let mut tbl = table::sized(
            "player-stats-rivals",
            p,
            columns.map(|(width, _)| width),
            6.,
        )
        .border_0()
        .shadow_none()
        .rounded(px(0.0))
        .bg(Hsla::transparent_black())
        .accessibility_label(t(locale, "rivals"))
        .column_count(columns.len())
        .row_count(rows.len() + 1)
        .child(header_row);

        let entity = cx.entity().downgrade();
        for (index, rival) in rows.into_iter().enumerate() {
            let recent =
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(3.0))
                    .children(rival.recent.iter().map(|outcome| {
                        let (key, fg, bg, border) = match outcome {
                            MatchOutcome::Win => {
                                ("winShort", p.success_text, p.success_bg, p.success_border)
                            }
                            MatchOutcome::Loss => (
                                "lossShort",
                                p.danger_text,
                                p.danger_bg,
                                p.danger_pill_border,
                            ),
                            MatchOutcome::Undecided => {
                                ("undecidedShort", p.muted, p.surface_alt, p.border)
                            }
                        };
                        div()
                            .h_flex()
                            .items_center()
                            .justify_center()
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded(px(3.0))
                            .border_1()
                            .border_color(border)
                            .bg(bg)
                            .text_micro()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(t(locale, key))
                    }));

            // Rich breakdown tooltip (checker rate, cube rate, average net luck).
            let mut detail_parts: Vec<String> = Vec::new();
            if let Some(chk) = rival.own_checker_rate {
                detail_parts.push(format!(
                    "{}: {}",
                    t(locale, "checkerRate"),
                    format_pr(locale, chk)
                ));
            }
            if let Some(cub) = rival.own_cube_rate {
                detail_parts.push(format!(
                    "{}: {}",
                    t(locale, "cubeRate"),
                    format_pr(locale, cub)
                ));
            }
            if let Some(luck) = rival.avg_net_luck {
                detail_parts.push(format!(
                    "{}: {}",
                    t(locale, "netLuck"),
                    format_equity(locale, luck)
                ));
            }
            let detail_tip: Option<SharedString> =
                (!detail_parts.is_empty()).then(|| SharedString::from(detail_parts.join(" · ")));

            let mut row = table::row(
                SharedString::from(format!("player-stats-rival-{index}")),
                index + 2,
                p,
            );
            if let Some(tip) = detail_tip {
                row = row.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
            }
            let name = cell(1).font_weight(FontWeight::MEDIUM).truncate();
            let name = if let Some(profile_id) = rival.profile_id {
                let entity = entity.clone();
                row = table::activatable(row, p)
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.surface_alt))
                    .on_click(move |_, _, cx| {
                        let _ = entity.update(cx, |_, cx| {
                            cx.emit(PlayerDetailEvent::OpenPlayer(PlayerSelection::Real(
                                profile_id,
                            )));
                        });
                    });
                name.text_color(p.accent)
            } else {
                name.text_color(p.text)
            };

            let compare_cell = if let Some(profile_id) = rival.profile_id {
                let cmp_entity = entity.clone();
                let cmp_tip: SharedString =
                    format!("{} · {}", t(locale, "compareShort"), rival.name).into();
                let h2h = entity.clone();
                cell(9)
                    .h_flex()
                    .justify_end()
                    .child(
                        gpui_kit::base::Button::new(SharedString::from(format!(
                            "rival-only-{index}"
                        )))
                        .accessibility_label(t(locale, "headToHead"))
                        .text_meta()
                        .px(px(4.))
                        .child("H2H")
                        .tooltip(move |w, cx| Tooltip::new(t(locale, "headToHead")).build(w, cx))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            let _ = h2h.update(cx, |v, cx| {
                                v.on_user_filter_change(
                                    StatsFilter {
                                        opponent: Some(profile_id),
                                        ..v.filter
                                    },
                                    cx,
                                )
                            });
                        }),
                    )
                    .child(
                        gpui_kit::base::Button::new(SharedString::from(format!(
                            "player-stats-rival-compare-{index}"
                        )))
                        .accessibility_label(cmp_tip.clone())
                        .h_flex()
                        .items_center()
                        .justify_center()
                        .w(px(24.0))
                        .h(px(22.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.surface)
                        .text_meta()
                        .text_color(p.muted)
                        .cursor_pointer()
                        .hover(move |s| {
                            s.bg(p.selected).border_color(p.accent).text_color(p.accent)
                        })
                        .tooltip(move |window, cx| Tooltip::new(cmp_tip.clone()).build(window, cx))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            let _ = cmp_entity.update(cx, |_, cx| {
                                cx.emit(PlayerDetailEvent::CompareWith(PlayerSelection::Real(
                                    profile_id,
                                )));
                            });
                        })
                        .child("⇄"),
                    )
            } else {
                cell(9)
            };

            tbl = tbl.child(
                row.child(name.child(rival.name.clone()))
                    .child(
                        cell(2)
                            .tabular_nums()
                            .text_right()
                            .text_color(p.text)
                            .child(format_int(locale, rival.record.matches as i64)),
                    )
                    .child(
                        cell(3)
                            .tabular_nums()
                            .text_right()
                            .text_color(if rival.analysed_matches > 0 {
                                p.text
                            } else {
                                p.muted
                            })
                            .child(format!(
                                "{}/{}",
                                rival.analysed_matches, rival.record.matches
                            )),
                    )
                    .child(
                        cell(4)
                            .tabular_nums()
                            .text_right()
                            .text_color(p.text)
                            .child(format!("{}–{}", rival.record.wins, rival.record.losses)),
                    )
                    .child(
                        cell(5)
                            .tabular_nums()
                            .text_right()
                            .text_color(p.text)
                            .child(rival.record.win_rate().map_or_else(
                                || "—".to_owned(),
                                |rate| format_percent(locale, rate, 0),
                            )),
                    )
                    .child(
                        cell(6)
                            .tabular_nums()
                            .text_right()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(rate_text(locale, rival.rate)),
                    )
                    .child(
                        cell(7)
                            .tabular_nums()
                            .text_right()
                            .text_color(p.muted)
                            .child(rate_text(locale, rival.opponent_rate)),
                    )
                    .child(cell(8).child(recent))
                    .child(compare_cell),
            );
        }
        section.child(table::scroll("player-stats-rivals-scroll", tbl))
    }

    fn render_luck(
        &self,
        stats: &PlayerStats,
        locale: Locale,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let luck = &stats.luck;
        let entity = cx.entity().downgrade();
        let mode_entity = entity.clone();
        let mode_radios = RadioGroup::horizontal("player-stats-luck-mode")
            .flex_none()
            .selected_index(
                LuckChartMode::ALL
                    .iter()
                    .position(|&mode| mode == self.luck_mode),
            )
            .children(LuckChartMode::ALL.iter().map(|mode| mode.label(locale)))
            .on_change(move |&index, _, cx| {
                let mode = LuckChartMode::ALL[index];
                let _ = mode_entity.update(cx, |view, cx| {
                    if view.luck_mode != mode {
                        view.luck_mode = mode;
                        cx.emit(PlayerDetailEvent::PrefChanged(PlayersPrefUpdate::LuckMode(
                            mode.as_pref_str().to_owned(),
                        )));
                        cx.notify();
                    }
                });
            });

        let control = match self.luck {
            LuckState::Running => Some(
                ActionButton::new("player-stats-luck-stop")
                    .icon(ActionIconName::Close)
                    .label(t(locale, "stopLuck"))
                    .ghost()
                    .palette(p)
                    .on_click(move |_, _, cx| {
                        let _ = entity.update(cx, |view, cx| view.stop_luck(cx));
                    }),
            ),
            LuckState::Stopped | LuckState::Failed if luck.pending > 0 => Some(
                ActionButton::new("player-stats-luck-resume")
                    .icon(ActionIconName::Analysis)
                    .label(t(locale, "resumeLuck"))
                    .ghost()
                    .palette(p)
                    .on_click(move |_, _, cx| {
                        let _ = entity.update(cx, |view, cx| view.resume_luck(cx));
                    }),
            ),
            _ => None,
        };

        let header_controls = div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(mode_radios)
            .children(control)
            .child(info_icon_tooltip(
                "player-stats-luck-info",
                t(locale, "luckHint"),
                p,
            ));

        let per_match_avg = (!luck.points.is_empty())
            .then(|| luck.points.iter().map(|pt| pt.net()).sum::<f64>() / luck.points.len() as f64);
        let own_average = (!luck.points.is_empty())
            .then(|| luck.points.iter().map(|pt| pt.own).sum::<f64>() / luck.points.len() as f64);
        let total_games: usize = luck.points.iter().map(|pt| pt.games.max(1)).sum();
        let per_game_avg = (total_games > 0)
            .then(|| luck.points.iter().map(|pt| pt.net()).sum::<f64>() / total_games as f64);
        let skipped: usize = luck.points.iter().map(|pt| pt.skipped_rolls).sum();

        let luck_color = |val: Option<f64>| match val {
            Some(v) if v < -0.005 => p.bad_text,
            Some(v) if v > 0.005 => p.success_text,
            Some(_) => p.text,
            None => p.muted,
        };

        let mut running_sum = 0.0_f64;
        let bar_points: Vec<SignedBarPoint> = luck
            .points
            .iter()
            .map(|pt| {
                let net = pt.net();
                let value = match self.luck_mode {
                    LuckChartMode::PerMatch => net,
                    LuckChartMode::PerGame => net / pt.games.max(1) as f64,
                    LuckChartMode::Per100Rolls => pt.net_per_100_rolls().unwrap_or(0.0),
                    LuckChartMode::Cumulative => {
                        running_sum += net;
                        running_sum
                    }
                };
                SignedBarPoint {
                    value,
                    match_id: Some(pt.match_id),
                }
            })
            .collect();

        let (chart_style, chart_avg, avg_label) = match self.luck_mode {
            LuckChartMode::PerMatch => (
                LuckBarStyle::SignedBars,
                per_match_avg,
                per_match_avg.map(|v| {
                    SharedString::from(format!(
                        "{} {}",
                        t(locale, "luckAverage"),
                        format_equity(locale, v)
                    ))
                }),
            ),
            LuckChartMode::PerGame => (
                LuckBarStyle::SignedBars,
                per_game_avg,
                per_game_avg.map(|v| {
                    SharedString::from(format!(
                        "{} {}",
                        t(locale, "luckAverage"),
                        format_equity(locale, v)
                    ))
                }),
            ),
            LuckChartMode::Per100Rolls => (
                LuckBarStyle::SignedBars,
                luck.luck_per_100_rolls,
                luck.luck_per_100_rolls.map(|v| {
                    SharedString::from(format!(
                        "{} {}",
                        t(locale, "luckAverage"),
                        format_equity(locale, v)
                    ))
                }),
            ),
            LuckChartMode::Cumulative => (
                LuckBarStyle::Cumulative,
                None,
                bar_points.last().map(|pt| {
                    SharedString::from(format!(
                        "{} {}",
                        t(locale, "luckCumulative"),
                        format_equity(locale, pt.value)
                    ))
                }),
            ),
        };

        let compact_metric = |lbl: &'static str, val: String, color: Hsla| {
            div()
                .h_flex()
                .items_baseline()
                .gap(px(5.0))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface_alt)
                .child(div().text_meta().text_color(p.muted).child(lbl))
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(color)
                        .child(val),
                )
        };

        let svl = &stats.skill_vs_luck;
        let svl_chip = (svl.paired_matches > 0).then(|| {
            let full_tip: SharedString = I18n::format(
                locale,
                "player-insights",
                "outplayedSummary",
                &[
                    ("won", Param::from(svl.outplayed_matches as i64)),
                    ("total", Param::from(svl.paired_matches as i64)),
                ],
            )
            .into();
            div()
                .id("player-stats-skill-vs-luck")
                .h_flex()
                .items_baseline()
                .gap(px(6.0))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface_alt)
                .tooltip(move |window, cx| Tooltip::new(full_tip.clone()).build(window, cx))
                .child(
                    div()
                        .text_meta()
                        .text_color(p.muted)
                        .child(t(locale, "skillVsLuckTitle")),
                )
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(p.text)
                        .child(format!(
                            "{}/{} · {} {}/{}",
                            svl.outplayed_matches,
                            svl.paired_matches,
                            t(locale, "winShort"),
                            svl.won_matches,
                            svl.paired_matches,
                        )),
                )
        });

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

        let open_entity = cx.entity().downgrade();
        let chart_el = (!bar_points.is_empty()).then(|| {
            div()
                .id("player-stats-luck-chart")
                .test_support()
                .role(gpui_kit::Role::Group)
                .aria_label(t(locale, "luckChart"))
                .child(signed_bars(
                    SignedBarsConfig {
                        id: "player-stats-luck-bars".into(),
                        points: bar_points,
                        tooltip: &|index, value| {
                            let pt = &luck.points[index];
                            let fmt_label = if pt.match_length == 0 {
                                I18n::t(locale, "app", "common.moneyGame").to_owned()
                            } else {
                                I18n::format_points(locale, i64::from(pt.match_length))
                            };
                            format!(
                                "{} · {} · {} {} ({} {} / {} {})",
                                pt.played,
                                fmt_label,
                                self.luck_mode.label(locale),
                                format_equity(locale, value),
                                t(locale, "legendOwn"),
                                format_equity(locale, pt.own),
                                t(locale, "legendOpponents"),
                                format_equity(locale, pt.opponent),
                            )
                            .into()
                        },
                        average: chart_avg,
                        average_label: avg_label,
                        style: chart_style,
                        locale,
                        on_select_match: Some(Rc::new(move |match_id, _, cx| {
                            let _ = open_entity.update(cx, |_, cx| {
                                cx.emit(PlayerDetailEvent::OpenMatch(match_id));
                            });
                        })),
                    },
                    p,
                    window,
                    cx,
                ))
        });

        card_with_header(t(locale, "luck"), header_controls, p)
            .flex_1()
            .min_w(px(420.0))
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(compact_metric(
                        t(locale, "netLuck"),
                        per_match_avg.map_or_else(|| "—".to_owned(), |v| format_equity(locale, v)),
                        luck_color(per_match_avg),
                    ))
                    .child(compact_metric(
                        t(locale, "luckPer100Rolls"),
                        luck.luck_per_100_rolls
                            .map_or_else(|| "—".to_owned(), |v| format_equity(locale, v)),
                        luck_color(luck.luck_per_100_rolls),
                    ))
                    .child(compact_metric(
                        t(locale, "ownLuck"),
                        own_average.map_or_else(|| "—".to_owned(), |v| format_equity(locale, v)),
                        p.text,
                    ))
                    .child(compact_metric(
                        t(locale, "luckMatches"),
                        format_int(locale, luck.points.len() as i64),
                        p.text,
                    ))
                    .when_some(svl_chip, |this, el| this.child(el)),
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
            .when_some(chart_el, |this, el| this.child(el))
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
    }

    fn render_dice(
        &self,
        stats: &PlayerStats,
        locale: Locale,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity().downgrade();
        let radios = RadioGroup::horizontal("player-stats-dice-phase")
            .flex_none()
            .selected_index(
                DicePhaseFilter::ALL
                    .iter()
                    .position(|&phase| phase == self.dice_phase),
            )
            .children(DicePhaseFilter::ALL.iter().map(|phase| phase.label(locale)))
            .on_change(move |&index, _, cx| {
                let phase = DicePhaseFilter::ALL[index];
                let _ = entity.update(cx, |view, cx| {
                    if view.dice_phase != phase {
                        view.dice_phase = phase;
                        cx.emit(PlayerDetailEvent::PrefChanged(
                            PlayersPrefUpdate::DicePhase(phase.as_pref_str().to_owned()),
                        ));
                        cx.notify();
                    }
                });
            });

        let header_controls = div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(radios)
            .child(info_icon_tooltip(
                "player-stats-dice-info",
                t(locale, "diceHint"),
                p,
            ));

        let (own_counts, opp_counts, expected_shares, expected_doubles_rate, _expected_pips) =
            match self.dice_phase {
                DicePhaseFilter::All => {
                    let mut own_sum = RollCounts::default();
                    let mut opp_sum = RollCounts::default();
                    let mut opening_rolls = 0usize;
                    let mut other_rolls = 0usize;
                    for entry in &stats.dice.phases {
                        sum_roll_counts(&mut own_sum, &entry.own);
                        sum_roll_counts(&mut opp_sum, &entry.opponent);
                        let n = entry.own.rolls() + entry.opponent.rolls();
                        if entry.phase == DicePhase::Opening {
                            opening_rolls += n;
                        } else {
                            other_rolls += n;
                        }
                    }
                    let total_n = opening_rolls + other_rolls;
                    let (open_w, other_w) = if total_n > 0 {
                        (
                            opening_rolls as f64 / total_n as f64,
                            other_rolls as f64 / total_n as f64,
                        )
                    } else {
                        (0.0, 1.0)
                    };
                    let exp: Vec<f64> = ROLLS
                        .iter()
                        .map(|[low, high]| {
                            if low == high {
                                other_w * (1.0 / 36.0)
                            } else {
                                open_w * (2.0 / 30.0) + other_w * (2.0 / 36.0)
                            }
                        })
                        .collect();
                    let exp_dbl = other_w * (1.0 / 6.0);
                    let exp_pips = open_w * EXPECTED_OPENING_PIPS + other_w * EXPECTED_PIPS;
                    (own_sum, opp_sum, exp, exp_dbl, exp_pips)
                }
                single => {
                    let target = match single {
                        DicePhaseFilter::Opening => DicePhase::Opening,
                        DicePhaseFilter::Contact => DicePhase::Contact,
                        DicePhaseFilter::Race => DicePhase::Race,
                        DicePhaseFilter::All => unreachable!(),
                    };
                    let entry = stats.dice.phases.iter().find(|e| e.phase == target);
                    let opening = target == DicePhase::Opening;
                    let exp: Vec<f64> = ROLLS
                        .iter()
                        .map(|[low, high]| match (opening, low == high) {
                            (true, true) => 0.0,
                            (true, false) => 2.0 / 30.0,
                            (false, true) => 1.0 / 36.0,
                            (false, false) => 2.0 / 36.0,
                        })
                        .collect();
                    (
                        entry.map(|e| e.own.clone()).unwrap_or_default(),
                        entry.map(|e| e.opponent.clone()).unwrap_or_default(),
                        exp,
                        if opening { 0.0 } else { 1.0 / 6.0 },
                        if opening {
                            EXPECTED_OPENING_PIPS
                        } else {
                            EXPECTED_PIPS
                        },
                    )
                }
            };

        let (own_n, own_avg, own_dbl, own_var) = roll_pip_stats(&own_counts);
        let (opp_n, opp_avg, _opp_dbl, opp_var) = roll_pip_stats(&opp_counts);

        let doubles_text = own_dbl.map_or_else(
            || "—".to_owned(),
            |rate| {
                format!(
                    "{} (vs {})",
                    format_percent(locale, rate, 1),
                    format_percent(locale, expected_doubles_rate, 1)
                )
            },
        );
        let pip_diff_text = match (own_avg, opp_avg, own_var, opp_var) {
            (Some(a), Some(b), Some(va), Some(vb)) if own_n > 0 && opp_n > 0 => {
                let se = (va / own_n as f64 + vb / opp_n as f64).sqrt();
                format!(
                    "{} ± {}",
                    format_signed_decimal(locale, a - b, 2, 2),
                    format_decimal(locale, se, 2, 2)
                )
            }
            _ => "—".to_owned(),
        };

        let items: Vec<RollShareItem> = ROLLS
            .iter()
            .enumerate()
            .map(|(index, [low, high])| {
                let roll_lbl = format!("{high}{low}");
                let own_c = own_counts.counts[index];
                let opp_c = opp_counts.counts[index];
                let own_share = if own_n > 0 {
                    own_c as f64 / own_n as f64
                } else {
                    0.0
                };
                let opp_share = if opp_n > 0 {
                    opp_c as f64 / opp_n as f64
                } else {
                    0.0
                };
                let exp_share = expected_shares[index];
                let tip = I18n::format(
                    locale,
                    "player-insights",
                    "diceTooltip",
                    &[
                        ("roll", Param::from(roll_lbl.clone())),
                        (
                            "own",
                            Param::from(format!(
                                "{} ({})",
                                format_percent(locale, own_share, 1),
                                format_int(locale, own_c as i64)
                            )),
                        ),
                        (
                            "opponent",
                            Param::from(format!(
                                "{} ({})",
                                format_percent(locale, opp_share, 1),
                                format_int(locale, opp_c as i64)
                            )),
                        ),
                        (
                            "expected",
                            Param::from(format_percent(locale, exp_share, 1)),
                        ),
                    ],
                );
                RollShareItem {
                    label: roll_lbl,
                    own_share,
                    opponent_share: opp_share,
                    expected_share: exp_share,
                    tooltip: tip.into(),
                }
            })
            .collect();

        let compact_metric = |lbl: &'static str, val: String, color: Hsla| {
            div()
                .h_flex()
                .items_baseline()
                .gap(px(5.0))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface_alt)
                .child(div().text_meta().text_color(p.muted).child(lbl))
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(color)
                        .child(val),
                )
        };

        let own_summary = match own_avg {
            Some(avg) => format!(
                "{} ({})",
                format_int(locale, own_n as i64),
                format_decimal(locale, avg, 2, 2)
            ),
            None => format_int(locale, own_n as i64),
        };
        let opp_summary = match opp_avg {
            Some(avg) => format!(
                "{} ({})",
                format_int(locale, opp_n as i64),
                format_decimal(locale, avg, 2, 2)
            ),
            None => format_int(locale, opp_n as i64),
        };

        card_with_header(t(locale, "dice"), header_controls, p)
            .flex_1()
            .min_w(px(420.0))
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(compact_metric(
                        t(locale, "openingRollsWon"),
                        {
                            let won = stats.dice.opening_rolls_won;
                            let lost = stats.dice.opening_rolls_lost;
                            if won + lost > 0 {
                                format!(
                                    "{} ({won}–{lost})",
                                    format_percent(locale, won as f64 / (won + lost) as f64, 0)
                                )
                            } else {
                                "—".to_owned()
                            }
                        },
                        p.text,
                    ))
                    .child(compact_metric(t(locale, "ownRolls"), own_summary, p.text))
                    .child(compact_metric(
                        t(locale, "opponentRolls"),
                        opp_summary,
                        p.text,
                    ))
                    .child(compact_metric(
                        t(locale, "doublesRate"),
                        doubles_text,
                        p.text,
                    ))
                    .child(compact_metric(
                        t(locale, "pipDiffSe"),
                        pip_diff_text,
                        p.text,
                    )),
            )
            .child(
                div()
                    .id("player-stats-roll-shares")
                    .test_support()
                    .role(gpui_kit::Role::Group)
                    .aria_label(t(locale, "rollShares"))
                    .child(roll_shares("player-stats-dice-bars", items, p, window, cx)),
            )
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap(px(14.0))
                    .child(legend_dot(t(locale, "legendOwn"), p.accent, p))
                    .child(legend_dot(t(locale, "legendOpponents"), p.muted, p))
                    .child(legend_dot(t(locale, "legendExpected"), p.warning_text, p)),
            )
    }
}

impl Render for PlayerStatsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let entity = cx.entity().downgrade();
        let analysis_sources = self.stats.as_ref().map(|s| s.analysis_sources);
        let filters = filter_bar(
            FilterBarOptions {
                id: "player-stats-period",
                filter: self.filter,
                databases: &self.databases,
                analysis_sources,
                loading: self.loading,
                extra_slot: None,
            },
            locale,
            p,
            window,
            cx,
            move |filter, _, cx| {
                let _ = entity.update(cx, |view, cx| view.on_user_filter_change(filter, cx));
            },
        );
        let frame = div()
            .id("player-stats")
            .size_full()
            .min_h(px(0.))
            .test_support()
            .v_flex()
            .gap(px(14.0))
            .child(filters);
        let mut root = div()
            .id("stats-content")
            .track_scroll(&self.scroll)
            .v_flex()
            .gap(px(12.))
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .when_some(self.error.clone(), |this, error| {
                this.child(
                    StatusBanner::new("player-stats-error", BannerKind::Error, error).palette(p),
                )
            });

        if let Some(stats) = &self.stats {
            root = root.child(self.render_summary(stats, locale, p, cx));
        }

        let Some(stats) = &self.stats else {
            return frame.child(root.child(note(
                if self.loading {
                    I18n::t(locale, "player-directory", "loading")
                } else {
                    t(locale, "noMatches")
                },
                p,
            )));
        };

        root = root.child(self.render_trend_section(locale, p, cx));
        // Match lengths and rivals
        let row_tables = div()
            .h_flex()
            .flex_wrap()
            .items_start()
            .gap(px(14.0))
            .child(self.render_lengths(stats, locale, p, cx))
            .child(self.render_rivals(stats, locale, p, cx));

        // Luck and dice
        let row_charts = div()
            .h_flex()
            .flex_wrap()
            .items_start()
            .gap(px(14.0))
            .child(self.render_luck(stats, locale, p, window, cx))
            .child(self.render_dice(stats, locale, p, window, cx));

        frame.child(root.child(row_tables).child(row_charts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configure_app;
    use crate::local_state::LocalUiState;
    use chrono::NaiveDate;
    use gpui_kit::{WindowOptions, test::TestWindowExt};
    use neondojo::player_insights::{
        AnalysisSourceMix, DicePhaseStats, DiceStats, LengthStats, LuckPoint, LuckStats,
        MatchRecord, RivalStats, SkillVsLuckStats,
    };
    use std::sync::{Arc, Mutex};
    use uuid::Uuid;

    const DICE_PHASES: [DicePhase; 3] = [DicePhase::Opening, DicePhase::Contact, DicePhase::Race];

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
            selection: Vec::new(),
            unrated: vec![Uuid::new_v4()],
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
                analysed_matches: 2,
                rate: Some(6.4),
                opponent_rate: Some(7.1),
                own_checker_rate: Some(5.8),
                own_cube_rate: Some(7.6),
                avg_net_luck: Some(0.25),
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
                    own_rolls: 42,
                    opponent_rolls: 40,
                    skipped_rolls: 2,
                }],
                total_own_rolls: 42,
                total_opponent_rolls: 40,
                luck_per_100_rolls: Some(0.3658),
                method: "test",
            },
            skill_vs_luck: SkillVsLuckStats {
                paired_matches: 2,
                outplayed_matches: 2,
                won_matches: 1,
                points: Vec::new(),
            },
            analysis_sources: AnalysisSourceMix {
                native_matches: 2,
                imported_matches: 0,
            },
        }
    }

    #[test]
    fn form_delta_compares_last_ten_against_career() {
        let mut pts = Vec::new();
        for i in 0..12u32 {
            pts.push(PlayerRatingPoint {
                contribution: Default::default(),
                match_id: Uuid::new_v4(),
                date: NaiveDate::from_ymd_opt(2026, 1, 1 + i).unwrap().into(),
                profile: "2-ply".into(),
                value: if i < 2 { 10.0 } else { 4.0 },
                decisions: 100,
                checker_value: None,
                cube_value: None,
            });
        }
        let form = Form::new(&pts, &pts);
        assert!(form.previous.is_none());
        assert_eq!(form.recent, Some(4.));
        assert_eq!(form.career, Some(5.));
        let mut history = pts.clone();
        history.extend(pts.iter().skip(2).cloned());
        assert!((Form::new(&history[..20], &history).previous.unwrap() + 1.2).abs() < 1e-8);
        assert_eq!(Form::new(&pts[2..3], &pts).recent, Some(4.));
        assert_eq!(Form::new(&pts[2..], &pts).spread, Some(0.));
    }

    #[gpui_kit::test]
    fn one_selected_rating_uses_its_profile_for_recent_and_career_pr(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            let player = InsightPlayer::Profile(Uuid::new_v4());
            let rival = Uuid::new_v4();
            let id = Uuid::new_v4();
            let point = |name: &str, value| PlayerRatingPoint {
                contribution: Default::default(),
                match_id: id,
                date: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap().into(),
                profile: name.to_owned(),
                value,
                decisions: 100,
                checker_value: None,
                cube_value: None,
            };
            let selected = "Example; 3-ply cubeful deterministic";
            let filter = StatsFilter {
                rating_profile: Some(neondojo::player_insights::rating_profile_id(selected)),
                ..Default::default()
            };
            let view = cx.new(|cx| {
                PlayerStatsView::new(
                    player,
                    vec![],
                    filter,
                    vec![],
                    gpui_kit::ScrollHandle::new(),
                    cx,
                )
            });
            view.update(cx, |view, cx| {
                let mut report = sample_stats(rival);
                report.record.matches = 1;
                report
                    .selection
                    .push(neondojo::player_insights::StatsMatch {
                        id,
                        opponent: None,
                        opponent_profile: Some(rival),
                        score: None,
                        outcome: MatchOutcome::Undecided,
                        own_rate: None,
                        opponent_rate: None,
                    });
                view.stats = Some(report);
                let other = point("Example; 2-ply cubeful deterministic", 9.);
                view.set_history(vec![other.clone(), point(selected, 2.)], cx);
                assert_eq!((view.form.recent, view.form.career), (Some(2.), Some(2.)));
                let snapshot = view.snapshot().unwrap();
                view.set_history(vec![other], cx);
                let csv = serde_json::to_value(snapshot).unwrap();
                assert_eq!(csv["record"]["matches"], 1);
                let form = &csv["performance_rating"];
                assert_eq!(form["profile"], selected);
                assert_eq!(form["recent"], 2.);
                assert_eq!(form["career"], 2.);
                assert_eq!(form["rated_matches"], 1);
                assert!(form["previous_ten_delta"].is_null());
                assert!(form["spread"].is_null());
                assert_eq!((view.form.recent, view.form.career), (None, None));
                assert_eq!(view.form.rated, 0);
            });
        });
    }

    #[gpui_kit::test]
    fn stats_render_every_section_open_rival_and_compare_rival(cx: &mut gpui_kit::TestAppContext) {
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
                        Vec::new(),
                        gpui_kit::ScrollHandle::new(),
                        cx,
                    )
                })
            })
            .unwrap()
        });
        let opened = Arc::new(Mutex::new(Vec::new()));
        let compared = Arc::new(Mutex::new(Vec::new()));
        let analyzed = Arc::new(Mutex::new(0usize));
        cx.update(|cx| {
            let opened = opened.clone();
            let compared = compared.clone();
            let analyzed = analyzed.clone();
            cx.subscribe(&view, move |_, event: &PlayerDetailEvent, _| match event {
                PlayerDetailEvent::OpenPlayer(sel) => opened.lock().unwrap().push(*sel),
                PlayerDetailEvent::CompareWith(sel) => compared.lock().unwrap().push(*sel),
                PlayerDetailEvent::AnalyzeUnrated(_) => *analyzed.lock().unwrap() += 1,
                _ => {}
            })
            .detach();
            view.update(cx, |view, cx| {
                let mut report = sample_stats(rival);
                let mut points = vec![];
                for index in 0..4 {
                    let id = Uuid::new_v4();
                    points.push(PlayerRatingPoint {
                        contribution: Default::default(),
                        match_id: id,
                        date: NaiveDate::from_ymd_opt(2026, 1, index + 1).unwrap().into(),
                        profile: "2-ply".into(),
                        value: if index == 0 { 10. } else { 2. },
                        decisions: 100,
                        checker_value: None,
                        cube_value: None,
                    });
                    if index > 0 {
                        report
                            .selection
                            .push(neondojo::player_insights::StatsMatch {
                                id,
                                opponent: None,
                                opponent_profile: Some(rival),
                                score: None,
                                outcome: neondojo::player_insights::MatchOutcome::Undecided,
                                own_rate: None,
                                opponent_rate: None,
                            });
                    }
                }
                view.stats = Some(report);
                view.set_history(points, cx);
                assert_eq!(view.active_trend_points(cx).len(), 3);
                assert_eq!(view.form.recent, Some(2.));
                assert_eq!(view.form.career, Some(4.));

                view.luck = LuckState::Stopped;
                cx.notify();
            });
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            for id in [
                "player-stats-kpi-strip",
                "player-stats-trend-empty",
                "player-stats-analyze-unrated",
                "player-stats-lengths",
                "player-stats-rivals",
                "player-stats-rival-compare-0",
                "player-stats-roll-shares",
                "player-stats-luck-chart",
                "player-stats-luck-resume",
            ] {
                assert!(window.try_find(id).is_some(), "{id}");
            }
            window.click("player-stats-rival-0", cx);
            window.click("player-stats-rival-compare-0", cx);
            window.click("player-stats-analyze-unrated", cx);
        })
        .unwrap();
        assert_eq!(*opened.lock().unwrap(), [PlayerSelection::Real(rival)]);
        assert_eq!(*compared.lock().unwrap(), [PlayerSelection::Real(rival)]);
        assert_eq!(*analyzed.lock().unwrap(), 1);
    }

    #[gpui_kit::test]
    fn stats_set_active_pauses_luck_and_set_filter_updates_without_reemitting(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (_window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|cx| {
                    PlayerStatsView::new(
                        InsightPlayer::Profile(Uuid::new_v4()),
                        Vec::new(),
                        StatsFilter::default(),
                        Vec::new(),
                        gpui_kit::ScrollHandle::new(),
                        cx,
                    )
                })
            })
            .unwrap()
        });
        let emitted_filters = Arc::new(Mutex::new(0usize));
        cx.update(|cx| {
            let emitted_filters = emitted_filters.clone();
            cx.subscribe(&view, move |_, event: &PlayerDetailEvent, _| {
                if matches!(event, PlayerDetailEvent::FilterChanged(_)) {
                    *emitted_filters.lock().unwrap() += 1;
                }
            })
            .detach();
            view.update(cx, |view, cx| {
                view.luck = LuckState::Running;
                view.set_active(false, cx);
                assert_eq!(view.luck, LuckState::Idle);
                assert!(!view.active);

                let next = StatsFilter {
                    independent_only: true,
                    last_n_matches: Some(25),
                    ..StatsFilter::default()
                };
                view.set_filter(next, cx);
                assert_eq!(view.filter(), next);
            });
        });
        assert_eq!(*emitted_filters.lock().unwrap(), 0);
    }
}
