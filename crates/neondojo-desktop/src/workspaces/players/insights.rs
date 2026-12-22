//! Insights tab of a player profile.
//!
//! Sortable group comparisons, optional radar, and a docked or floating
//! inspector for the largest losses within the same match selection.

use super::dialogs::open_add_decision_to_deck_dialog;
use super::insight_charts::{
    CubeQuadrantConfig, QuadrantPoint, RadarConfig, RadarSeries, cube_quadrant, radar,
};
use super::insight_common::{
    DualFigureDelta, FilterBarOptions, PlayerDetailEvent, PlayersPrefUpdate, RankingMode,
    StatsFilter, card_with_header, category_label, cube_kind_label, dual_figure, figure,
    figure_with_subtext, filter_bar, impact_text, info_icon_tooltip, insight_player, legend_dot,
    note, note_advice, note_label, rate_text, score_situation_label, t, theme_label,
};
use super::summary::PlayerSelection;
use crate::app_context::{DesktopAppContext, themed_board};
use crate::events::DecisionSearchPreset;
use crate::i18n::{current_locale, format_domain_error, format_facade_task_result};
use crate::local_state::{LocalUiState, TrainingView};
use crate::review::severity::SeverityStyle;
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::tokio_bridge::spawn_facade_read;
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::choice::ChoiceGroup;
use crate::ui::icons::{ActionIconName, action_icon};
use crate::ui::modal::ModalBusyLock;
use crate::ui::searchable_select::searchable_select;
use crate::workspaces::positions::decision_dialogs::DecisionPracticeDialogView;
use crate::workspaces::positions::decision_search::DecisionHitRow;
use crate::workspaces::positions::game_plan_label;
use crate::workspaces::positions::practice_board::position_to_board_position;
use crate::workspaces::study::common::preview_for_notation;
use gpui_kit::{
    AppContext, BorrowAppContext, Context, Div, Entity, EventEmitter, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Task, TestSupportExt, Window,
    base::StyledExt,
    component::{searchable_list::SearchableListItem, tooltip::Tooltip},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::databases::Database;
use neondojo::player_insights::{
    CategoryInsight, CubeErrorCount, CubeStageCount, CubeTendency, InsightCategory, InsightFocus,
    InsightPlayer, MAX_INSIGHT_DECISIONS, PlayerInsights, RATE_SCALE, Rate,
};
use neondojo::recurring_mistakes::{CubeStage, DecisionKind, MistakeKind};
use neondojo_board::{BoardView, BoardViewMode};
use neondojo_i18n::{
    I18n, Locale, Param, format_decimal, format_equity, format_int, format_percent,
    format_signed_decimal, localize_decision,
};
use std::rc::Rc;

const CUBE_KINDS: [MistakeKind; 4] = [
    MistakeKind::MissedDouble,
    MistakeKind::PrematureDouble,
    MistakeKind::WrongTake,
    MistakeKind::WrongPass,
];

/// Sample-size threshold below which decision counts are dimmed with a caution tooltip.
const SMALL_SAMPLE_THRESHOLD: usize = 30;
/// Minimum width left for analytics after docking the inspector.
const MIN_ANALYTICS_WIDTH: f32 = 560.0;

/// A profile to overlay in Insights.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct CompareChoice {
    pub player: InsightPlayer,
    pub name: SharedString,
}

impl SearchableListItem for CompareChoice {
    type Value = InsightPlayer;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn value(&self) -> &InsightPlayer {
        &self.player
    }
}

pub struct PlayerInsightsView {
    scroll: gpui_kit::ScrollHandle,
    player: InsightPlayer,
    player_name: Option<String>,
    filter: StatsFilter,
    databases: Vec<Database>,
    insights: Option<PlayerInsights>,
    loading: bool,
    error: Option<SharedString>,
    deck_notice: Option<SharedString>,
    luck_calculating: bool,
    // Persisted view prefs
    ranking_mode: RankingMode,
    saved: Option<TrainingView>,
    radar_capped: bool,
    radar_visible: bool,
    sidebar_width: f32,
    inspector_width: f32,
    drawer_open: bool,
    ranking_focus: gpui_kit::FocusHandle,
    // Full-directory comparison state
    compare_choices: Vec<CompareChoice>,
    compare: Option<CompareChoice>,
    compare_insights: Option<PlayerInsights>,
    compare_loading: bool,
    comparison_error: Option<SharedString>,
    // Sticky Error Inspector state
    pub(super) focus: InsightFocus,
    hits: Vec<DecisionHitRow>,
    hits_loading: bool,
    hits_error: Option<SharedString>,
    keep_hit: Option<String>,
    selected_hit_index: usize,
    show_best_arrow: bool,
    board: Entity<BoardView>,
    // Background tasks
    pub(super) report_query: Option<neondojo::player_insights::PlayerStatsQuery>,
    comparison_query: Option<neondojo::player_insights::PlayerStatsQuery>,
    _load_task: Option<Task<()>>,
    _compare_task: Option<Task<()>>,
    _compare_name_task: Option<Task<()>>,
    _hits_task: Option<Task<()>>,
}

impl EventEmitter<PlayerDetailEvent> for PlayerInsightsView {}

impl PlayerInsightsView {
    pub fn new(
        player: InsightPlayer,
        player_name: Option<String>,
        filter: StatsFilter,
        databases: Vec<Database>,
        compare_choices: Vec<CompareChoice>,
        scroll: gpui_kit::ScrollHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        let (ranking_mode, radar_capped) =
            cx.try_global::<LocalUiState>()
                .map_or((RankingMode::Absolute, true), |state| {
                    (
                        RankingMode::from_pref_str(&state.players.ranking_mode),
                        state.players.radar_capped,
                    )
                });

        let board = cx.new(|cx| {
            let mut b = themed_board("insight-inspector-board", cx);
            b.set_show_pip_counts(true, cx);
            b.set_show_player_bars(false, cx);
            b
        });

        let mut view = Self {
            scroll,
            player,
            player_name,
            filter,
            databases,
            insights: None,
            loading: false,
            error: None,
            deck_notice: None,
            luck_calculating: false,
            ranking_mode,
            saved: cx.try_global::<LocalUiState>().and_then(|state| {
                state
                    .players
                    .training_views
                    .iter()
                    .find(|item| item.query.player == player)
                    .cloned()
            }),
            radar_capped,
            radar_visible: false,
            sidebar_width: 280.,
            inspector_width: 390.,
            drawer_open: false,
            ranking_focus: cx.focus_handle(),
            compare_choices,
            compare: None,
            compare_insights: None,
            compare_loading: false,
            comparison_error: None,
            focus: InsightFocus::All,
            hits: Vec::new(),
            hits_loading: false,
            hits_error: None,
            keep_hit: None,
            selected_hit_index: 0,
            show_best_arrow: false,
            board,
            comparison_query: None,
            report_query: None,
            _load_task: None,
            _compare_task: None,
            _compare_name_task: None,
            _hits_task: None,
        };
        view.load(false, cx);
        view
    }

    pub(super) fn exportable(&self) -> Option<&PlayerInsights> {
        if self.loading
            || self.compare_loading
            || self.error.is_some()
            || (self.compare.is_some() && self.comparison_export().is_none())
        {
            return None;
        }
        self.insights.as_ref()
    }

    pub(super) fn comparison_export(
        &self,
    ) -> Option<(neondojo::player_insights::PlayerStatsQuery, &PlayerInsights)> {
        self.compare.as_ref()?;
        Some((self.comparison_query?, self.compare_insights.as_ref()?))
    }

    pub fn player(&self) -> InsightPlayer {
        self.player
    }

    pub fn set_sidebar_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if self.sidebar_width != width {
            self.sidebar_width = width;
            cx.notify();
        }
    }

    pub fn set_player_name(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        if self.player_name != name {
            self.player_name = name;
            cx.notify();
        }
    }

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

    pub fn set_compare_choices(&mut self, choices: Vec<CompareChoice>, cx: &mut Context<Self>) {
        if self.compare_choices != choices {
            self.compare_choices = choices;
            cx.notify();
        }
    }

    pub fn filter_matches(&self, filter: StatsFilter) -> bool {
        self.filter == filter
    }

    pub fn set_filter(&mut self, filter: StatsFilter, cx: &mut Context<Self>) {
        if self.filter == filter {
            return;
        }
        self.filter = filter;
        if self.filter.last_n_matches.is_none()
            && self
                .compare
                .as_ref()
                .is_some_and(|c| c.player == self.player)
        {
            self.compare = None;
        }
        self.load(true, cx);
        self.load_compare(true, cx);
    }

    /// Reloads the report and comparison in place.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.load(false, cx);
        self.load_compare(false, cx);
    }

    pub fn update_luck(
        &mut self,
        filter: StatsFilter,
        avg: Option<f64>,
        done: usize,
        pending: usize,
        cx: &mut Context<Self>,
    ) {
        if self.filter == filter
            && let Some(report) = &mut self.insights
        {
            report.luck_per_match = avg;
            report.luck_matches = done;
            report.luck_pending = pending;
            cx.notify();
        }
    }

    pub fn set_luck_calculating(&mut self, calculating: bool, cx: &mut Context<Self>) {
        if self.luck_calculating != calculating {
            self.luck_calculating = calculating;
            cx.notify();
        }
    }

    /// Selects a comparison target (from Rivals `Compare ⇄` or another workspace),
    /// resolving its display name from local choices or the backend if needed.
    pub fn set_compare_target(
        &mut self,
        selection: PlayerSelection,
        known_name: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let target = insight_player(selection);
        if target == self.player {
            return;
        }
        let resolved_name = known_name.or_else(|| {
            self.merged_compare_choices(current_locale(cx))
                .into_iter()
                .find(|c| c.player == target)
                .map(|c| c.name)
        });
        let placeholder: SharedString = resolved_name
            .clone()
            .unwrap_or_else(|| I18n::t(current_locale(cx), "player-directory", "loading").into());
        self.compare = Some(CompareChoice {
            player: target,
            name: placeholder,
        });
        self.compare_insights = None;
        self.load_compare(false, cx);
        if resolved_name.is_none() {
            self.resolve_compare_name(selection, cx);
        }
        cx.notify();
    }

    fn resolve_compare_name(&mut self, selection: PlayerSelection, cx: &mut Context<Self>) {
        let target = insight_player(selection);
        let Some(task) = spawn_facade_read(cx, move |facade| async move {
            match selection {
                PlayerSelection::Real(id) => facade
                    .get_player_summary(id)
                    .await
                    .map(|d| d.profile.display_name),
                PlayerSelection::Virtual(id) => {
                    facade.get_virtual_profile(id).await.map(|v| v.profile.name)
                }
            }
        }) else {
            return;
        };
        self._compare_name_task = Some(cx.spawn(async move |this, cx| {
            let Ok(Ok(name)) = task.await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                if let Some(cmp) = &mut view.compare
                    && cmp.player == target
                {
                    cmp.name = name.into();
                    cx.notify();
                }
            });
        }));
    }

    fn on_user_filter_change(&mut self, filter: StatsFilter, cx: &mut Context<Self>) {
        if self.filter == filter {
            return;
        }
        self.set_filter(filter, cx);
        cx.emit(PlayerDetailEvent::FilterChanged(filter));
    }

    /// Merges virtual/recent compare choices with the current selection,
    /// deduped by `InsightPlayer` and excluding the active player.
    fn merged_compare_choices(&self, locale: Locale) -> Vec<CompareChoice> {
        let mut out: Vec<CompareChoice> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut push_unique = |choice: CompareChoice| {
            if choice.player != self.player && seen.insert(choice.player) {
                out.push(choice);
            }
        };
        if let Some(active) = &self.compare {
            push_unique(active.clone());
        }
        for choice in &self.compare_choices {
            push_unique(choice.clone());
        }
        if self.filter.last_n_matches.is_some() {
            out.insert(
                0,
                CompareChoice {
                    player: self.player,
                    name: t(locale, "previousWindow").into(),
                },
            );
        }
        out
    }

    fn load(&mut self, debounce: bool, cx: &mut Context<Self>) {
        let query = self.filter.query(self.player);
        let locale = current_locale(cx);
        let Some(task) = spawn_facade_read(cx, move |facade| async move {
            if debounce {
                tokio::time::sleep(std::time::Duration::from_millis(110)).await;
            }
            facade.get_player_insights(query).await
        }) else {
            return;
        };
        self._hits_task = None;
        self.keep_hit = self
            .hits
            .get(self.selected_hit_index)
            .map(DecisionHitRow::ref_key);
        self.insights = None;
        self.hits.clear();
        self.hits_loading = false;
        self.deck_notice = None;
        self.hits_error = None;
        self.loading = true;
        self.error = None;
        cx.notify();
        self._load_task = Some(cx.spawn(async move |this, cx| {
            let result = format_facade_task_result(locale, task.await);
            let _ = this.update(cx, |view, cx| {
                view.loading = false;
                match result {
                    Ok(insights) => {
                        view.report_query = Some(query);
                        view.insights = Some(insights);
                        view.load_hits(cx);
                    }
                    Err(error) => view.error = Some(error.into()),
                }
                cx.notify();
            });
        }));
    }

    fn set_compare(&mut self, player: Option<InsightPlayer>, cx: &mut Context<Self>) {
        let choices = self.merged_compare_choices(current_locale(cx));
        self.compare =
            player.and_then(|player| choices.into_iter().find(|choice| choice.player == player));
        self.compare_insights = None;
        self.load_compare(false, cx);
        cx.notify();
    }

    fn load_compare(&mut self, debounce: bool, cx: &mut Context<Self>) {
        self.comparison_error = None;
        self.compare_insights = None;
        let Some(compare) = &self.compare else {
            self.compare_loading = false;
            self._compare_task = None;
            return;
        };
        let mut query = self.filter.query(compare.player);
        query.previous_window = compare.player == self.player;
        if !query.previous_window {
            query.opponent = None;
        }
        let locale = current_locale(cx);
        let Some(task) = spawn_facade_read(cx, move |facade| async move {
            if debounce {
                tokio::time::sleep(std::time::Duration::from_millis(110)).await;
            }
            facade.get_player_insights(query).await
        }) else {
            return;
        };
        self.compare_loading = true;
        cx.notify();
        self._compare_task = Some(cx.spawn(async move |this, cx| {
            let result = format_facade_task_result(locale, task.await);
            let _ = this.update(cx, |view, cx| {
                view.comparison_query = result.as_ref().ok().map(|_| query);
                view.compare_loading = false;
                match result {
                    Ok(insights) => view.compare_insights = Some(insights),
                    Err(error) => view.comparison_error = Some(error.into()),
                }
                cx.notify();
            });
        }));
    }

    fn set_focus(&mut self, focus: InsightFocus, cx: &mut Context<Self>) {
        self.drawer_open = true;
        // A second click on the focused group returns to every error.
        self.focus = if self.focus == focus {
            InsightFocus::All
        } else {
            focus
        };
        self.selected_hit_index = 0;
        self.show_best_arrow = false;
        self.deck_notice = None;
        self.load_hits(cx);
        cx.notify();
    }

    fn clear_focus(&mut self, cx: &mut Context<Self>) {
        if self.focus != InsightFocus::All {
            self.focus = InsightFocus::All;
            self.selected_hit_index = 0;
            self.show_best_arrow = false;
            self.deck_notice = None;
            self.load_hits(cx);
            cx.notify();
        }
    }

    fn select_hit(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.hits.len() {
            self.selected_hit_index = index;
            self.show_best_arrow = false;
            self.sync_board(cx);
            cx.notify();
        }
    }

    fn toggle_played_best(&mut self, cx: &mut Context<Self>) {
        self.show_best_arrow = !self.show_best_arrow;
        self.sync_board(cx);
        cx.notify();
    }

    fn load_hits(&mut self, cx: &mut Context<Self>) {
        let query = self.filter.query(self.player);
        let focus = self.focus;
        let locale = current_locale(cx);
        let Some(task) = spawn_facade_read(cx, move |facade| async move {
            facade
                .list_player_insight_decisions(query, focus, MAX_INSIGHT_DECISIONS)
                .await
        }) else {
            return;
        };
        let keep = self.keep_hit.take();
        self.hits.clear();
        self.deck_notice = None;
        self.hits_error = None;
        self.show_best_arrow = false;
        self.hits_loading = true;
        cx.notify();
        self._hits_task = Some(cx.spawn(async move |this, cx| {
            let result = task
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| {
                    result.map_err(|error| format_domain_error(locale, &error).to_string())
                })
                .and_then(|values| {
                    values
                        .into_iter()
                        .map(serde_json::from_value)
                        .collect::<Result<Vec<DecisionHitRow>, _>>()
                        .map_err(|error| error.to_string())
                });
            let _ = this.update(cx, |view, cx| {
                view.hits_loading = false;
                match result {
                    Ok(values) => {
                        view.hits = values;
                        view.selected_hit_index = keep
                            .as_ref()
                            .and_then(|k| view.hits.iter().position(|v| v.ref_key() == *k))
                            .unwrap_or(0);
                        view.sync_board(cx);
                    }
                    Err(error) => view.hits_error = Some(error.into()),
                }
                cx.notify();
            });
        }));
    }

    fn sync_board(&mut self, cx: &mut Context<Self>) {
        let Some(hit) = self.hits.get(self.selected_hit_index) else {
            return;
        };
        let position = position_to_board_position(&hit.position, false);
        let notation = if self.show_best_arrow {
            &hit.best
        } else {
            &hit.played
        };
        let preview = (hit.kind == "checker")
            .then(|| preview_for_notation(&hit.position, notation))
            .flatten();
        let players = hit.players.clone();
        let pending_cube = hit.kind == "cube_response";
        self.board.update(cx, |board, cx| {
            board.set_show_pip_counts(true, cx);
            board.set_position(position, cx);
            board.set_players(players[0].clone(), players[1].clone(), cx);
            board.set_cube_offer_pending(pending_cube, cx);
            board.set_preview(preview, BoardViewMode::Arrows, cx);
        });
    }

    fn practice(&mut self, varied: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut games = std::collections::HashSet::new();
        let questions: Vec<_> = self
            .hits
            .iter()
            .filter(|h| {
                h.practicable
                    && (!varied || games.insert((h.position.match_uuid, h.reference.game_no)))
            })
            .cloned()
            .collect();
        if questions.is_empty() {
            return;
        }
        let facade = cx
            .try_global::<DesktopAppContext>()
            .and_then(DesktopAppContext::facade);
        let busy = ModalBusyLock::new_entity(false, cx);
        let dialog = cx
            .new(|cx| DecisionPracticeDialogView::new(facade, questions, busy.clone(), window, cx));
        DecisionPracticeDialogView::open_modal(dialog, busy, window, cx);
    }

    fn add_active_hit_to_deck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hit) = self.hits.get(self.selected_hit_index) else {
            return;
        };
        let refs = vec![hit.reference.clone()];
        let entity = cx.entity().downgrade();
        open_add_decision_to_deck_dialog(
            refs,
            Rc::new(move |summary, cx| {
                let _ = entity.update(cx, |view, cx| {
                    view.deck_notice = Some(summary);
                    cx.notify();
                });
            }),
            window,
            cx,
        );
    }

    fn build_search_preset(&self) -> DecisionSearchPreset {
        let mut preset = DecisionSearchPreset {
            report: Some(self.filter.query(self.player)),
            min_loss: Some(0.0),
            player_name: self.player_name.clone(),
            database_id: self.filter.database_id,
            independent_only: self.filter.independent_only.then_some(true),
            period: self.filter.period.map(|p| p.as_pref_str().to_owned()),
            ..Default::default()
        };
        match self.focus {
            InsightFocus::All => {}
            InsightFocus::Score(s) => preset.score_situation = Some(s),
            InsightFocus::Stage(s) => preset.cube_stage = Some(s),
            InsightFocus::Category(cat) => {
                if let Some(plan) = cat.game_plan() {
                    preset.game_plan = Some(plan);
                    preset.kind = Some(DecisionKind::Checker);
                } else if cat == InsightCategory::Doubling {
                    preset.kind = Some(DecisionKind::CubeOffer);
                } else if cat == InsightCategory::Taking {
                    preset.kind = Some(DecisionKind::CubeResponse);
                }
            }
            InsightFocus::Theme(theme) => {
                preset.checker_theme = Some(theme);
                preset.kind = Some(DecisionKind::Checker);
            }
            InsightFocus::Note(coach_note) => {
                preset.coach_note = Some(coach_note);
                preset.kind = Some(DecisionKind::Checker);
            }
            InsightFocus::Cube(kind) => {
                preset.cube_error = Some(kind);
            }
        }
        preset
    }

    fn contribution(&self, report: &PlayerInsights) -> Option<f64> {
        let loss = match self.focus {
            InsightFocus::All => report.own.loss,
            InsightFocus::Category(c) => {
                report.categories.iter().find(|v| v.category == c)?.own.loss
            }
            InsightFocus::Theme(t) => report.themes.iter().find(|v| v.theme == t)?.own.loss,
            InsightFocus::Note(n) => report.notes.iter().find(|v| v.note == n)?.own.loss,
            InsightFocus::Score(s) => {
                report
                    .score_situations
                    .iter()
                    .find(|v| v.situation == s)?
                    .own
                    .loss
            }
            InsightFocus::Cube(k) => match k {
                MistakeKind::MissedDouble => report.cube.missed_doubles.loss,
                MistakeKind::PrematureDouble => report.cube.wrong_doubles.loss,
                MistakeKind::WrongTake => report.cube.wrong_takes.loss,
                MistakeKind::WrongPass => report.cube.wrong_passes.loss,
                _ => return None,
            },
            InsightFocus::Stage(s) => match s {
                CubeStage::InitialDouble => report.cube_stages.initial_double.loss,
                CubeStage::Redouble => report.cube_stages.redouble.loss,
                CubeStage::InitialTake => report.cube_stages.initial_take.loss,
                CubeStage::RecubeTake => report.cube_stages.recube_take.loss,
            },
        };
        Self::pr_cost_of(loss, report.own.decisions)
    }

    fn save_training(&mut self, cx: &mut Context<Self>) {
        let Some(report) = &self.insights else {
            return;
        };
        let Some(contribution) = self.contribution(report) else {
            return;
        };
        let view = TrainingView {
            query: self.filter.query(self.player),
            period: self
                .filter
                .period
                .map_or("all", super::insight_common::StatsPeriod::as_pref_str)
                .to_owned(),
            focus: self.focus,
            reference: self.compare.as_ref().map(|c| c.player),
            saved_at: chrono::Utc::now().timestamp_micros(),
            contribution,
            decisions: report.own.decisions,
        };
        if cx.has_global::<LocalUiState>() {
            cx.update_global::<LocalUiState, _>(|state, _| {
                let views = &mut state.players.training_views;
                views.retain(|v| v.query.player != self.player);
                views.push(view.clone());
                #[cfg(not(test))]
                state.save_debounced(LocalUiState::default_path());
            });
        }
        self.saved = Some(view);
        cx.notify();
    }

    fn recall_training(&mut self, fresh: bool, cx: &mut Context<Self>) {
        let Some(saved) = self.saved.clone() else {
            return;
        };
        let q = saved.query;
        self.filter = StatsFilter {
            period: super::insight_common::StatsPeriod::from_pref_str(&saved.period),
            rating_profile: q.rating_profile,
            independent_only: q.independent_only,
            database_id: q.database_id,
            format: q.format,
            last_n_matches: q.last_n_matches,
            opponent: q.opponent,
            added_after: if fresh {
                Some(saved.saved_at)
            } else {
                q.added_after
            },
        };
        self.focus = saved.focus;
        self.compare = None;
        self.comparison_error = None;
        self.compare_insights = None;
        self._compare_task = None;
        self.compare_loading = false;
        self.load(false, cx);
        if let Some(target) = saved.reference {
            if target == self.player {
                if !fresh {
                    self.set_compare(Some(target), cx);
                }
            } else {
                let selection = match target {
                    InsightPlayer::Profile(id) => PlayerSelection::Real(id),
                    InsightPlayer::Virtual(id) => PlayerSelection::Virtual(id),
                };
                self.set_compare_target(selection, None, cx);
            }
        }
        cx.emit(PlayerDetailEvent::FilterChanged(self.filter));
        cx.notify();
    }

    fn report_actions(
        &self,
        wide_split: bool,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> Div {
        let button = |id: &'static str, label: &'static str, action: Option<bool>| {
            let ent = cx.entity().downgrade();
            ActionButton::new(id)
                .label(t(locale, label))
                .palette(p)
                .ghost()
                .on_click(move |_, _, cx| {
                    let _ = ent.update(cx, |v, cx| match action {
                        None => v.save_training(cx),
                        Some(fresh) => v.recall_training(fresh, cx),
                    });
                })
        };
        let mut row = div().h_flex().flex_wrap().gap(px(8.)).items_center();
        if let Some(insights) = &self.insights {
            let luck_entity = cx.entity().downgrade();
            let analyze_entity = cx.entity().downgrade();
            let unrated = insights.unrated.len();
            if unrated > 0 {
                row = row.child(
                    div().pt(px(2.0)).child(
                        ActionButton::new("player-insights-analyze-unrated")
                            .icon(ActionIconName::Analysis)
                            .label(I18n::format(
                                locale,
                                "player-insights",
                                "analysisSelection",
                                &[("count", Param::from(unrated as i64))],
                            ))
                            .ghost()
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                let _ = analyze_entity.update(cx, |v, cx| {
                                    if let Some(r) = &v.insights {
                                        cx.emit(PlayerDetailEvent::AnalyzeUnrated(
                                            r.unrated.clone(),
                                        ));
                                    }
                                });
                            }),
                    ),
                );
            }

            if insights.luck_pending > 0 {
                if self.luck_calculating {
                    row = row.child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(4.0))
                            .text_meta()
                            .text_color(p.muted)
                            .child(action_icon(ActionIconName::Loading, 11.0, p.muted))
                            .child(I18n::t(locale, "player-directory", "loading")),
                    );
                } else if insights.matches > 0 {
                    row = row.child(
                        div().pt(px(2.0)).child(
                            ActionButton::new("player-insights-start-luck")
                                .icon(ActionIconName::Dice)
                                .label(t(locale, "startLuckCalc"))
                                .ghost()
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    let _ = luck_entity.update(cx, |_, cx| {
                                        cx.emit(PlayerDetailEvent::StartLuckCalculation);
                                    });
                                }),
                        ),
                    );
                }
            }
        }
        if self.insights.as_ref().is_some_and(|r| r.own.decisions > 0) {
            let radar_toggle = cx.entity().downgrade();
            let drawer_toggle = cx.entity().downgrade();
            row = row
                .child(
                    ActionButton::new("toggle-player-radar")
                        .label(t(locale, "radarToggle"))
                        .toggle(self.radar_visible)
                        .palette(p)
                        .on_click(move |_, _, cx| {
                            let _ = radar_toggle.update(cx, |v, cx| {
                                v.radar_visible = !v.radar_visible;
                                cx.notify();
                            });
                        }),
                )
                .when(!wide_split, |el| {
                    el.child(
                        ActionButton::new("toggle-player-inspector")
                            .label(self.focus_label(locale))
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                let _ = drawer_toggle.update(cx, |v, cx| {
                                    v.drawer_open = true;
                                    cx.notify();
                                });
                            }),
                    )
                });
            row = row.child(button(
                "save-training",
                if self.saved.is_some() {
                    "updateTraining"
                } else {
                    "saveTraining"
                },
                None,
            ));
        }
        if let Some(saved) = &self.saved {
            row = row
                .child(button("recall-training", "recallTraining", Some(false)))
                .child(button("fresh-training", "sinceSave", Some(true)));
            let mut query = self.filter.query(self.player);
            query.since = saved.query.since;
            query.added_after = saved.query.added_after;
            if self.focus == saved.focus
                && query == saved.query
                && self.filter.added_after == Some(saved.saved_at)
                && self
                    .filter
                    .period
                    .map_or("all", super::insight_common::StatsPeriod::as_pref_str)
                    == saved.period
                && let Some(r) = &self.insights
                && let Some(now) = self.contribution(r)
            {
                row = row.child(note(
                    format!(
                        "{} · {} {} → {} (n={} → {}, Δ {})",
                        self.focus_label(locale),
                        t(locale, "prCostColumn"),
                        format_decimal(locale, saved.contribution, 2, 2),
                        format_decimal(locale, now, 2, 2),
                        saved.decisions,
                        r.own.decisions,
                        format_signed_decimal(locale, now - saved.contribution, 2, 2)
                    ),
                    p,
                ));
            }
        }
        row
    }

    fn focus_label(&self, locale: Locale) -> String {
        match self.focus {
            InsightFocus::All => t(locale, "allErrors").to_owned(),
            InsightFocus::Score(s) => score_situation_label(locale, s).to_owned(),
            InsightFocus::Stage(s) => {
                crate::workspaces::positions::cube_stage_label(locale, s).to_owned()
            }
            InsightFocus::Category(category) => category_label(locale, category).to_owned(),
            InsightFocus::Theme(theme) => theme_label(locale, theme).to_owned(),
            InsightFocus::Note(coach_note) => note_label(locale, coach_note).to_owned(),
            InsightFocus::Cube(kind) => cube_kind_label(locale, kind).to_owned(),
        }
    }

    fn compare_slot(
        &self,
        locale: Locale,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let choices = self.merged_compare_choices(current_locale(cx));
        let select = searchable_select(
            "player-insights-compare",
            choices,
            self.compare.as_ref().map(|choice| choice.player),
            |view: &mut Self, player, _, cx| view.set_compare(Some(player), cx),
            window,
            cx,
        )
        .accessibility_label(t(locale, "compareWith"))
        .placeholder(t(locale, "compareNone"))
        .search_placeholder(I18n::t(locale, "player-directory", "searchHint"));

        let entity = cx.entity().downgrade();
        div()
            .h_flex()
            .items_center()
            .gap(px(6.0))
            .flex_none()
            .child(
                div()
                    .text_meta()
                    .text_color(p.muted)
                    .child(t(locale, "compareWith")),
            )
            .child(div().w(px(195.0)).flex_none().child(select))
            .when(self.compare.is_some(), |this| {
                this.child(
                    ActionButton::new("player-insights-compare-clear")
                        .icon(ActionIconName::Close)
                        .tooltip(t(locale, "compareClear"))
                        .ghost()
                        .dense_nav()
                        .palette(p)
                        .on_click(move |_, _, cx| {
                            let _ = entity.update(cx, |view, cx| view.set_compare(None, cx));
                        }),
                )
            })
            .when(self.compare_loading, |this| {
                this.child(action_icon(ActionIconName::Loading, 12.0, p.muted))
            })
            .into_any_element()
    }

    fn render_summary(
        &self,
        insights: &PlayerInsights,
        locale: Locale,
        p: NeonPalette,
    ) -> impl IntoElement + use<> {
        let cmp = self.compare_insights.as_ref();
        let cmp_name = self.compare.as_ref().map(|c| c.name.clone());

        let build_dual_rate =
            |label: &'static str, own: Rate, opp: Rate, cmp_rate: Option<Rate>| {
                let own_val = own.value();
                let opp_val = if self.compare.is_some() {
                    cmp_rate.and_then(|r| r.value())
                } else {
                    opp.value()
                };
                let delta = match (own_val, opp_val) {
                    (Some(o), Some(t_val)) => {
                        let diff = o - t_val;
                        Some(DualFigureDelta {
                            text: format_signed_decimal(locale, diff, 2, 2).into(),
                            favorable: diff <= 0.0,
                        })
                    }
                    _ => None,
                };
                let mut tile = dual_figure(
                    label,
                    rate_text(locale, own_val),
                    opp_val
                        .filter(|_| cmp_name.is_none())
                        .map(|v| rate_text(locale, Some(v)).into()),
                    delta,
                    p,
                );
                if let (Some(c_rate), Some(name)) = (cmp_rate, cmp_name.as_ref()) {
                    tile = tile.child(
                        div()
                            .text_meta()
                            .tabular_nums()
                            .text_color(p.warning_text)
                            .truncate()
                            .child(format!("{name}: {}", rate_text(locale, c_rate.value()))),
                    );
                }
                tile
            };

        let blunder_val = insights
            .blunder_rate
            .map_or_else(|| "—".to_owned(), |r| format_decimal(locale, r, 1, 1));
        let blunder_sub = insights.blunder_loss_share.map(|share| {
            SharedString::from(format!(
                "{} {}",
                format_percent(locale, share, 0),
                t(locale, "blunderShare").to_lowercase()
            ))
        });
        let mut blunder_tile = figure_with_subtext(
            t(locale, "blunderRate"),
            blunder_val,
            blunder_sub,
            if insights.blunder_rate.is_some_and(|r| r >= 3.0) {
                p.bad_text
            } else {
                p.text
            },
            p,
        );
        if let (Some(other), Some(name)) = (cmp, cmp_name.as_ref()) {
            blunder_tile = blunder_tile.child(
                div()
                    .text_meta()
                    .tabular_nums()
                    .text_color(p.warning_text)
                    .truncate()
                    .child(format!(
                        "{name}: {}",
                        other
                            .blunder_rate
                            .map_or_else(|| "—".to_owned(), |r| format_decimal(locale, r, 1, 1))
                    )),
            );
        }

        let win_val = insights
            .record
            .win_rate()
            .map_or_else(|| "—".to_owned(), |rate| format_percent(locale, rate, 0));
        let win_sub = Some(SharedString::from(format!(
            "{}–{}",
            format_int(locale, insights.record.wins as i64),
            format_int(locale, insights.record.losses as i64),
        )));
        let mut win_tile = figure_with_subtext(t(locale, "winRate"), win_val, win_sub, p.text, p);
        if let (Some(other), Some(name)) = (cmp, cmp_name.as_ref()) {
            win_tile = win_tile.child(
                div()
                    .text_meta()
                    .tabular_nums()
                    .text_color(p.warning_text)
                    .truncate()
                    .child(format!(
                        "{name}: {}",
                        other
                            .record
                            .win_rate()
                            .map_or_else(|| "—".to_owned(), |r| format_percent(locale, r, 0))
                    )),
            );
        }

        // Net luck tile with inline Calculate luck button when missing
        let luck_color = match insights.luck_per_match {
            Some(v) if v > 0.005 => p.success_text,
            Some(v) if v < -0.005 => p.bad_text,
            _ => p.text,
        };
        let mut luck_tile = figure(
            t(locale, "netLuck"),
            insights
                .luck_per_match
                .map_or_else(|| "—".to_owned(), |luck| format_equity(locale, luck)),
            luck_color,
            p,
        );
        luck_tile = luck_tile.child(note(
            format!(
                "{} / {}",
                insights.luck_matches,
                insights.luck_matches + insights.luck_pending
            ),
            p,
        ));
        if let (Some(other), Some(name)) = (cmp, cmp_name.as_ref()) {
            luck_tile = luck_tile.child(
                div()
                    .text_meta()
                    .tabular_nums()
                    .text_color(p.warning_text)
                    .truncate()
                    .child(format!(
                        "{name}: {}",
                        other
                            .luck_per_match
                            .map_or_else(|| "—".to_owned(), |l| format_equity(locale, l))
                    )),
            );
        }

        let analysed_tile = figure(
            t(locale, "analysedMatches"),
            I18n::format(
                locale,
                "player-insights",
                "analysedOf",
                &[
                    ("analysed", Param::from(insights.analysed_matches as i64)),
                    ("total", Param::from(insights.matches as i64)),
                ],
            ),
            p.text,
            p,
        );
        div()
            .id("player-insights-kpi-strip")
            .test_support()
            .h_flex()
            .flex_wrap()
            .items_stretch()
            .gap(px(8.0))
            .child(build_dual_rate(
                t(locale, "lossRate"),
                insights.own,
                insights.opponent,
                cmp.map(|c| c.own),
            ))
            .child(build_dual_rate(
                t(locale, "checkerRate"),
                insights.own_checker,
                insights.opponent_checker,
                cmp.map(|c| c.own_checker),
            ))
            .child(build_dual_rate(
                t(locale, "cubeRate"),
                insights.own_cube,
                insights.opponent_cube,
                cmp.map(|c| c.own_cube),
            ))
            .child(blunder_tile)
            .child(win_tile)
            .child(luck_tile)
            .child(analysed_tile)
    }

    fn render_radar(
        &self,
        insights: &PlayerInsights,
        locale: Locale,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let labels: Vec<String> = insights
            .categories
            .iter()
            .map(|entry| category_label(locale, entry.category).to_owned())
            .collect();
        let own: Vec<_> = insights
            .categories
            .iter()
            .map(|entry| entry.own.value())
            .collect();
        let opponent: Vec<_> = insights
            .categories
            .iter()
            .map(|entry| entry.opponent.value())
            .collect();
        let compare: Option<Vec<_>> = self.compare_insights.as_ref().map(|other| {
            insights
                .categories
                .iter()
                .map(|entry| {
                    other
                        .categories
                        .iter()
                        .find(|o| o.category == entry.category)
                        .and_then(|o| o.own.value())
                })
                .collect()
        });
        let compare_name = self.compare.as_ref().map(|choice| choice.name.clone());

        let tooltips: Vec<SharedString> = insights
            .categories
            .iter()
            .enumerate()
            .map(|(idx, entry)| {
                let mut parts = vec![format!(
                    "{} {}",
                    t(locale, "legendOwn"),
                    rate_text(locale, entry.own.value())
                )];
                parts.push(format!(
                    "{} {}",
                    t(locale, "legendOpponents"),
                    rate_text(locale, entry.opponent.value())
                ));
                if let (Some(cmp_vals), Some(name)) = (&compare, &compare_name)
                    && let Some(Some(cv)) = cmp_vals.get(idx)
                {
                    parts.push(format!("{name} {}", rate_text(locale, Some(*cv))));
                }
                parts.push(format!(
                    "n={}",
                    format_int(locale, entry.own.decisions as i64)
                ));
                SharedString::from(format!(
                    "{}: {}",
                    category_label(locale, entry.category),
                    parts.join(" · ")
                ))
            })
            .collect();

        let mut series = vec![
            RadarSeries {
                name: t(locale, "legendOpponents").into(),
                values: opponent,
                color: p.muted,
                filled: false,
            },
            RadarSeries {
                name: t(locale, "legendOwn").into(),
                values: own,
                color: p.accent,
                filled: true,
            },
        ];
        if let (Some(values), Some(name)) = (compare, compare_name.clone()) {
            series.push(RadarSeries {
                name,
                values,
                color: p.warning_text,
                filled: false,
            });
        }
        let selected_index = match self.focus {
            InsightFocus::Category(cat) => insights
                .categories
                .iter()
                .position(|entry| entry.category == cat),
            _ => None,
        };
        let categories: Vec<_> = insights.categories.iter().map(|e| e.category).collect();
        let select_entity = cx.entity().downgrade();
        let scale_entity = cx.entity().downgrade();

        let scale_toggle = div()
            .h_flex()
            .items_center()
            .gap(px(6.0))
            .child(
                ChoiceGroup::new("player-insights-radar-scale")
                    .selected_index(Some(if self.radar_capped { 0 } else { 1 }))
                    .children([t(locale, "radarScaleCapped"), t(locale, "radarScaleTrue")])
                    .on_change(move |&idx, _, cx| {
                        let capped = idx == 0;
                        let _ = scale_entity.update(cx, |view, cx| {
                            if view.radar_capped != capped {
                                view.radar_capped = capped;
                                cx.emit(PlayerDetailEvent::PrefChanged(
                                    PlayersPrefUpdate::RadarCapped(capped),
                                ));
                                cx.notify();
                            }
                        });
                    }),
            )
            .child(info_icon_tooltip(
                "player-insights-radar-info",
                t(locale, "radarHint"),
                p,
            ));

        card_with_header(t(locale, "radar"), scale_toggle, p)
            .child(
                div()
                    .id("player-insights-radar")
                    .test_support()
                    .role(gpui_kit::Role::Group)
                    .aria_label(t(locale, "radar"))
                    .child(radar(
                        RadarConfig {
                            id: "player-insights-radar-chart".into(),
                            labels,
                            tooltips,
                            series,
                            capped: self.radar_capped,
                            selected_index,
                            locale,
                            on_select: Some(Rc::new(move |idx, _, cx| {
                                if let Some(&category) = categories.get(idx) {
                                    let _ = select_entity.update(cx, |view, cx| {
                                        view.set_focus(InsightFocus::Category(category), cx);
                                    });
                                }
                            })),
                        },
                        p,
                        window,
                        cx,
                    )),
            )
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap(px(12.0))
                    .child(legend_dot(t(locale, "legendOwn"), p.accent, p))
                    .child(legend_dot(t(locale, "legendOpponents"), p.muted, p))
                    .when_some(compare_name, |this, name| {
                        this.child(legend_dot(name, p.warning_text, p))
                    }),
            )
    }

    /// Clickable row that highlights selection with `bg(p.selected)` + left accent bar,
    /// preserves selection background on hover, and renders a keyboard focus ring.
    #[allow(clippy::too_many_arguments)]
    fn focus_row_with_subtitle(
        &self,
        id: SharedString,
        focus: InsightFocus,
        cells: Vec<(String, Hsla, Option<f32>, bool)>,
        subtitle: Option<SharedString>,
        tooltip_hint: Option<SharedString>,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity().downgrade();
        let selected = self.focus == focus;
        let hover_bg = if selected { p.selected } else { p.surface_alt };

        let row_line = div()
            .h_flex()
            .w_full()
            .items_center()
            .gap(px(6.0))
            .children(cells.into_iter().map(|(text, color, width, right_align)| {
                let mut cell = div().text_label().tabular_nums().text_color(color);
                if right_align {
                    cell = cell.text_right();
                }
                match width {
                    Some(w) => cell.w(px(w)).flex_none().truncate(),
                    None => cell.flex_1().min_w(px(0.0)).truncate(),
                }
                .child(text)
            }));

        gpui_kit::base::Button::new(id)
            .items_stretch()
            .aria_selected(selected)
            .v_flex()
            .w_full()
            .gap(px(2.0))
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(4.0))
            .border_l_2()
            .border_color(if selected {
                p.accent
            } else {
                gpui_kit::hsla(0.0, 0.0, 0.0, 0.0)
            })
            .when(selected, |this| this.bg(p.selected))
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .focus_visible(move |style| style.border_1().border_color(p.accent))
            .when_some(tooltip_hint, |this, tip| {
                this.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .on_click(move |_, _, cx| {
                let _ = entity.update(cx, |view, cx| view.set_focus(focus, cx));
            })
            .child(row_line)
            .when_some(subtitle, |this, sub| {
                this.child(
                    div()
                        .w_full()
                        .text_meta()
                        .text_color(p.muted)
                        .when(!selected, |d| d.truncate())
                        .when(selected, |d| d.whitespace_normal())
                        .child(sub),
                )
            })
    }

    fn table_header(columns: &[(&str, Option<f32>, bool)], p: NeonPalette) -> Div {
        div()
            .h_flex()
            .w_full()
            .items_center()
            .gap(px(6.0))
            .px(px(8.0))
            .pb(px(4.0))
            .border_b_1()
            .border_color(p.border)
            .children(columns.iter().map(|&(label, width, right_align)| {
                let mut cell = div().text_table_heading().text_color(p.muted);
                if right_align {
                    cell = cell.text_right();
                }
                match width {
                    Some(w) => cell.w(px(w)).flex_none().truncate(),
                    None => cell.flex_1().min_w(px(0.0)).truncate(),
                }
                .child(label.to_owned())
            }))
    }

    fn impact_color(impact: Option<f64>, p: NeonPalette) -> Hsla {
        match impact {
            Some(value) if value > 0.005 => p.bad_text,
            Some(value) if value < -0.005 => p.success_text,
            _ => p.muted,
        }
    }

    fn trend_text_and_color(delta: Option<f64>, locale: Locale, p: NeonPalette) -> (String, Hsla) {
        match delta {
            Some(d) => {
                let col = if d < -0.05 {
                    p.success_text
                } else if d > 0.05 {
                    p.bad_text
                } else {
                    p.muted
                };
                (format_signed_decimal(locale, d, 1, 1), col)
            }
            None => ("—".to_owned(), p.muted),
        }
    }

    fn pr_cost_of(loss: f64, total_decisions: usize) -> Option<f64> {
        (total_decisions > 0).then(|| RATE_SCALE * loss / total_decisions as f64)
    }

    fn render_ranking(
        &self,
        insights: &PlayerInsights,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let mode_entity = cx.entity().downgrade();
        let controls = div()
            .h_flex()
            .items_center()
            .gap(px(6.0))
            .child(
                ChoiceGroup::new("player-insights-ranking-mode")
                    .selected_index(
                        RankingMode::ALL
                            .iter()
                            .position(|&m| m == self.ranking_mode),
                    )
                    .children(RankingMode::ALL.iter().map(|m| m.label(locale)))
                    .on_change(move |&idx, _, cx| {
                        let next = RankingMode::ALL[idx];
                        let _ = mode_entity.update(cx, |view, cx| {
                            if view.ranking_mode != next {
                                view.ranking_mode = next;
                                cx.emit(PlayerDetailEvent::PrefChanged(
                                    PlayersPrefUpdate::RankingMode(next.as_pref_str().to_owned()),
                                ));
                                cx.notify();
                            }
                        });
                    }),
            )
            .child(info_icon_tooltip(
                "player-insights-ranking-info",
                t(locale, "impactHint"),
                p,
            ));

        let mut rows = insights.categories.iter().collect::<Vec<_>>();
        let sort_key = |row: &CategoryInsight| match self.ranking_mode {
            RankingMode::Absolute => (row.own.decisions > 0).then_some(row.own.loss),
            RankingMode::Rate => row.own.value(),
            RankingMode::Impact => row.impact,
        };
        rows.sort_by(|a, b| {
            sort_key(b)
                .partial_cmp(&sort_key(a))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let reference = |entry: &CategoryInsight| self.reference_rate(entry);
        let maximum = rows
            .iter()
            .flat_map(|r| [r.own.value(), reference(r).value()])
            .flatten()
            .fold(0.01_f64, f64::max);
        let name = self.compare.as_ref().map_or_else(
            || t(locale, "legendOpponents").to_string(),
            |c| c.name.to_string(),
        );
        let id = if self.ranking_mode == RankingMode::Impact {
            "player-insights-ranking-impact"
        } else {
            "player-insights-ranking-absolute"
        };
        let mut body = div()
            .id(id)
            .test_support()
            .v_flex()
            .child(
                div()
                    .h_flex()
                    .gap(px(8.))
                    .text_meta()
                    .child(
                        div()
                            .text_color(p.accent)
                            .child(format!("● {}", t(locale, "legendOwn"))),
                    )
                    .child(
                        div()
                            .min_w(px(0.))
                            .truncate()
                            .text_color(p.warning_text)
                            .child(format!("■ {name}")),
                    )
                    .when(
                        self.compare_insights
                            .as_ref()
                            .is_some_and(|r| r.analysis_sources.is_mixed()),
                        |el| {
                            el.child(note(
                                I18n::t(locale, "player-directory", "mixedSourcesHint"),
                                p,
                            ))
                        },
                    ),
            )
            .child(Self::table_header(
                &[
                    (t(locale, "group"), None, false),
                    ("n / n", Some(93.), true),
                    (t(locale, "lossRate"), Some(100.), true),
                    (t(locale, "prCostColumn"), Some(64.), true),
                    (t(locale, "impact"), Some(60.), true),
                    (t(locale, "trendDeltaColumn"), Some(50.), true),
                ],
                p,
            ));
        let keys = cx.entity().downgrade();
        let groups = rows
            .iter()
            .map(|r| InsightFocus::Category(r.category))
            .collect::<Vec<_>>();
        body =
            body.track_focus(&self.ranking_focus.clone().tab_stop(true))
                .tab_index(0)
                .on_key_down(move |event: &gpui_kit::KeyDownEvent, _, cx| {
                    if event.keystroke.modifiers != Default::default() {
                        return;
                    }
                    let _ = keys.update(cx, |v, cx| {
                        let index = groups.iter().position(|g| *g == v.focus);
                        let next = match event.keystroke.key.as_str() {
                            "up" => index
                                .map_or(groups.len().saturating_sub(1), |i| i.saturating_sub(1)),
                            "down" => index.map_or(0, |i| i + 1),
                            "escape" => {
                                v.drawer_open = false;
                                v.clear_focus(cx);
                                cx.stop_propagation();
                                return;
                            }
                            _ => return,
                        };
                        if let Some(&group) = groups.get(next)
                            && group != v.focus
                        {
                            v.set_focus(group, cx);
                        }
                        cx.stop_propagation();
                    });
                });
        for row in rows {
            let other = reference(row);
            let small = row.own.decisions.min(other.decisions) < SMALL_SAMPLE_THRESHOLD;
            let (trend, trend_color) = Self::trend_text_and_color(row.trend_delta, locale, p);
            let contribution = Self::pr_cost_of(row.own.loss, insights.own.decisions)
                .filter(|_| row.own.decisions > 0);
            let fmt =
                |v: Option<f64>| v.map_or_else(|| "—".into(), |x| format_decimal(locale, x, 2, 2));
            let signed = row
                .impact
                .map_or_else(|| "—".into(), |v| format_signed_decimal(locale, v, 2, 2));
            let track = div()
                .relative()
                .mx(px(12.))
                .h(px(3.))
                .bg(p.border.opacity(0.55))
                .mb(px(5.))
                .when_some(other.value(), |el, v| {
                    el.child(
                        div()
                            .absolute()
                            .left(gpui_kit::relative((v / maximum) as f32))
                            .top(px(-3.))
                            .size(px(8.))
                            .bg(p.warning_text),
                    )
                })
                .when_some(row.own.value(), |el, v| {
                    el.child(
                        div()
                            .absolute()
                            .left(gpui_kit::relative((v / maximum) as f32))
                            .top(px(-2.))
                            .size(px(6.))
                            .rounded_full()
                            .bg(p.accent),
                    )
                });
            body = body
                .child(self.focus_row_with_subtitle(
                    format!("insight-category-{:?}", row.category).into(),
                    InsightFocus::Category(row.category),
                    vec![
                        (
                            category_label(locale, row.category).to_owned(),
                            p.text,
                            None,
                            false,
                        ),
                        (
                            format!(
                                "{}{} / {}",
                                if small { "*" } else { "" },
                                row.own.decisions,
                                other.decisions
                            ),
                            p.muted,
                            Some(93.),
                            true,
                        ),
                        (
                            format!("{} / {}", fmt(row.own.value()), fmt(other.value())),
                            p.text,
                            Some(100.),
                            true,
                        ),
                        (fmt(contribution), p.text, Some(64.), true),
                        (signed, Self::impact_color(row.impact, p), Some(60.), true),
                        (trend, trend_color, Some(50.), true),
                    ],
                    None,
                    small.then(|| t(locale, "smallSampleHint").into()),
                    p,
                    cx,
                ))
                .child(track);
        }
        card_with_header(t(locale, "strengthsWeaknesses"), controls, p)
            .child(body)
            .child(note(format!("* {}", t(locale, "smallSampleHint")), p))
    }

    fn reference_rate(&self, entry: &CategoryInsight) -> Rate {
        if self.compare.is_none() {
            return entry.opponent;
        }
        self.compare_insights
            .as_ref()
            .and_then(|r| r.categories.iter().find(|c| c.category == entry.category))
            .map(|c| c.own)
            .unwrap_or_default()
    }

    // Leave the actual opponent series intact for the explicitly labelled charts.
    fn apply_reference(&self, report: &mut PlayerInsights) {
        use neondojo::player_insights::impact;
        if self.compare.is_none() {
            return;
        }
        let other = self.compare_insights.as_ref();
        let total = report.own.decisions;
        for row in &mut report.categories {
            let r = self.reference_rate(row);
            row.impact = impact(row.own, r, row.own.decisions, r.decisions, total);
        }
        for row in &mut report.score_situations {
            row.impact = other
                .and_then(|r| {
                    r.score_situations
                        .iter()
                        .find(|s| s.situation == row.situation)
                })
                .and_then(|s| impact(row.own, s.own, row.own.decisions, s.own.decisions, total));
        }
        for row in &mut report.themes {
            row.impact = other.and_then(|r| {
                r.themes
                    .iter()
                    .find(|s| s.theme == row.theme)
                    .and_then(|s| {
                        impact(
                            row.own,
                            s.own,
                            report.own_checker.decisions,
                            r.own_checker.decisions,
                            total,
                        )
                    })
            });
        }
        for row in &mut report.notes {
            row.impact = other.and_then(|r| {
                r.notes.iter().find(|s| s.note == row.note).and_then(|s| {
                    impact(
                        row.own,
                        s.own,
                        report.own_checker.decisions,
                        r.own_checker.decisions,
                        total,
                    )
                })
            });
        }
    }

    fn checker_counts(
        &self,
        report: &PlayerInsights,
        own: u64,
        opponent: u64,
        other: Option<u64>,
        locale: Locale,
    ) -> SharedString {
        let reference = if let Some(cmp) = &self.compare {
            other.zip(self.compare_insights.as_ref()).map_or_else(
                || "—".to_string(),
                |(n, r)| format!("{} {n}/{}", cmp.name, r.own_checker.decisions),
            )
        } else {
            format!(
                "{} {opponent}/{}",
                t(locale, "legendOpponents"),
                report.opponent_checker.decisions
            )
        };
        format!(
            "{} {own}/{} · {reference}",
            t(locale, "legendOwn"),
            report.own_checker.decisions
        )
        .into()
    }

    fn render_themes(
        &self,
        insights: &PlayerInsights,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let per_100 = |errors: u64, base: Rate| {
            (base.decisions > 0).then(|| 100.0 * errors as f64 / base.decisions as f64)
        };
        let fmt_opt = |value: Option<f64>| {
            value.map_or_else(|| "—".to_owned(), |v| format_decimal(locale, v, 1, 1))
        };

        let mut entries: Vec<_> = insights
            .themes
            .iter()
            .filter(|e| e.errors_ge_error > 0 || e.own.decisions > 0 || e.opponent.decisions > 0)
            .collect();
        match self.ranking_mode {
            RankingMode::Absolute | RankingMode::Rate => {
                entries.sort_by(|a, b| b.own.loss.total_cmp(&a.own.loss));
            }
            RankingMode::Impact => {
                entries.sort_by(|a, b| {
                    b.impact
                        .unwrap_or(f64::MIN)
                        .total_cmp(&a.impact.unwrap_or(f64::MIN))
                });
            }
        }

        let has_compare = self.compare.is_some();
        let cmp_label: String = self
            .compare
            .as_ref()
            .filter(|_| has_compare)
            .map(|c| c.name.to_string())
            .unwrap_or_else(|| t(locale, "theirPer100").to_owned());

        let mut list = card_with_header(
            t(locale, "themes"),
            info_icon_tooltip("player-insights-themes-info", t(locale, "themesHint"), p),
            p,
        )
        .flex_1()
        .min_w(px(460.0));

        if entries.is_empty() {
            return list.child(
                div()
                    .id("player-insights-themes-empty")
                    .test_support()
                    .py(px(8.0))
                    .child(note(t(locale, "themesEmpty"), p)),
            );
        }

        list = list.child(Self::table_header(
            &[
                (t(locale, "theme"), None, false),
                (t(locale, "ownPer100"), Some(64.0), true),
                (&cmp_label, Some(64.0), true),
                (t(locale, "prCostColumn"), Some(58.0), true),
                ("n", Some(38.0), true),
                (t(locale, "trendDeltaColumn"), Some(46.0), true),
            ],
            p,
        ));

        let total_decisions = insights.own.decisions;
        for entry in entries {
            let own_count = entry.errors_ge_error;
            let own_rate = per_100(own_count, insights.own_checker);
            let second_val = if let Some(other) = &self.compare_insights {
                let c_entry = other.themes.iter().find(|t| t.theme == entry.theme);
                let c_rate = c_entry.and_then(|ce| {
                    let c_cnt = ce.errors_ge_error;
                    per_100(c_cnt, other.own_checker)
                });
                (fmt_opt(c_rate), p.warning_text)
            } else if self.compare.is_some() {
                ("—".to_owned(), p.muted)
            } else {
                let opp_rate = per_100(entry.opponent_errors_ge_error, insights.opponent_checker);
                (fmt_opt(opp_rate), p.muted)
            };

            let pr_cost = Self::pr_cost_of(entry.own.loss, total_decisions);
            let small = insights.own_checker.decisions < SMALL_SAMPLE_THRESHOLD;
            let (trend_txt, trend_col) = Self::trend_text_and_color(entry.trend_delta, locale, p);
            let tip = Some(
                self.checker_counts(
                    insights,
                    own_count,
                    entry.opponent_errors_ge_error,
                    self.compare_insights
                        .as_ref()
                        .and_then(|r| r.themes.iter().find(|e| e.theme == entry.theme))
                        .map(|e| e.errors_ge_error),
                    locale,
                ),
            );

            list = list.child(self.focus_row_with_subtitle(
                SharedString::from(format!("insight-theme-{}", entry.theme.label())),
                InsightFocus::Theme(entry.theme),
                vec![
                    (
                        theme_label(locale, entry.theme).to_owned(),
                        p.text,
                        None,
                        false,
                    ),
                    (fmt_opt(own_rate), p.accent, Some(64.0), true),
                    (second_val.0, second_val.1, Some(64.0), true),
                    (
                        pr_cost.map_or_else(|| "—".to_owned(), |v| format_decimal(locale, v, 2, 2)),
                        p.text,
                        Some(58.0),
                        true,
                    ),
                    (
                        format_int(locale, own_count as i64),
                        if small {
                            p.muted.opacity(0.65)
                        } else {
                            p.muted
                        },
                        Some(38.0),
                        true,
                    ),
                    (trend_txt, trend_col, Some(46.0), true),
                ],
                None,
                tip,
                p,
                cx,
            ));
        }
        list
    }

    fn render_notes(
        &self,
        insights: &PlayerInsights,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let per_100 = |errors: u64, base: Rate| {
            (base.decisions > 0).then(|| 100.0 * errors as f64 / base.decisions as f64)
        };
        let fmt_opt = |value: Option<f64>| {
            value.map_or_else(|| "—".to_owned(), |v| format_decimal(locale, v, 1, 1))
        };

        let mut notes: Vec<_> = insights
            .notes
            .iter()
            .filter(|entry| entry.errors_ge_error > 0 || entry.own.decisions > 0)
            .collect();
        match self.ranking_mode {
            RankingMode::Absolute | RankingMode::Rate => {
                notes.sort_by(|a, b| b.own.loss.total_cmp(&a.own.loss));
            }
            RankingMode::Impact => {
                notes.sort_by(|a, b| {
                    b.impact
                        .unwrap_or(f64::MIN)
                        .total_cmp(&a.impact.unwrap_or(f64::MIN))
                });
            }
        }

        let has_compare = self.compare.is_some();
        let cmp_label: String = self
            .compare
            .as_ref()
            .filter(|_| has_compare)
            .map(|c| c.name.to_string())
            .unwrap_or_else(|| t(locale, "theirPer100").to_owned());

        let mut list = card_with_header(
            t(locale, "coachNotes"),
            info_icon_tooltip("player-insights-notes-info", t(locale, "coachNotesHint"), p),
            p,
        )
        .flex_1()
        .min_w(px(460.0));

        if notes.is_empty() {
            return list.child(div().py(px(8.0)).child(note(t(locale, "noneYet"), p)));
        }

        list = list.child(Self::table_header(
            &[
                (t(locale, "note"), None, false),
                (t(locale, "ownPer100"), Some(64.0), true),
                (&cmp_label, Some(64.0), true),
                (t(locale, "prCostColumn"), Some(58.0), true),
                (t(locale, "trendDeltaColumn"), Some(46.0), true),
            ],
            p,
        ));

        let total_decisions = insights.own.decisions;
        for entry in notes {
            let own_count = entry.errors_ge_error;
            let own_rate = per_100(own_count, insights.own_checker);
            let second_val = if let Some(other) = &self.compare_insights {
                let c_entry = other.notes.iter().find(|n| n.note == entry.note);
                let c_rate = c_entry.and_then(|ce| {
                    let c_cnt = ce.errors_ge_error;
                    per_100(c_cnt, other.own_checker)
                });
                (fmt_opt(c_rate), p.warning_text)
            } else if self.compare.is_some() {
                ("—".to_owned(), p.muted)
            } else {
                let opp_rate = per_100(entry.opponent_errors_ge_error, insights.opponent_checker);
                (fmt_opt(opp_rate), p.muted)
            };
            let pr_cost = Self::pr_cost_of(entry.own.loss, total_decisions);
            let (trend_txt, trend_col) = Self::trend_text_and_color(entry.trend_delta, locale, p);
            let advice: SharedString = note_advice(locale, entry.note).into();

            list = list.child(
                self.focus_row_with_subtitle(
                    SharedString::from(format!("insight-note-{}", entry.note.bit())),
                    InsightFocus::Note(entry.note),
                    vec![
                        (
                            note_label(locale, entry.note).to_owned(),
                            p.text,
                            None,
                            false,
                        ),
                        (fmt_opt(own_rate), p.accent, Some(64.0), true),
                        (second_val.0, second_val.1, Some(64.0), true),
                        (
                            pr_cost.map_or_else(
                                || "—".to_owned(),
                                |v| format_decimal(locale, v, 2, 2),
                            ),
                            p.text,
                            Some(58.0),
                            true,
                        ),
                        (trend_txt, trend_col, Some(46.0), true),
                    ],
                    Some(advice),
                    Some(
                        self.checker_counts(
                            insights,
                            own_count,
                            entry.opponent_errors_ge_error,
                            self.compare_insights
                                .as_ref()
                                .and_then(|r| r.notes.iter().find(|e| e.note == entry.note))
                                .map(|e| e.errors_ge_error),
                            locale,
                        ),
                    ),
                    p,
                    cx,
                ),
            );
        }

        list.child(
            div()
                .pt(px(4.0))
                .child(note(t(locale, "notesOverlapHint"), p)),
        )
    }

    fn render_score_situations(
        &self,
        insights: &PlayerInsights,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let rows: Vec<_> = insights
            .score_situations
            .iter()
            .filter(|s| s.own.decisions > 0)
            .collect();
        if rows.is_empty() {
            return None;
        }
        let total_decisions = insights.own.decisions;
        let last_col_label = match self.ranking_mode {
            RankingMode::Absolute | RankingMode::Rate => t(locale, "prCostColumn"),
            RankingMode::Impact => t(locale, "impact"),
        };

        let mut tbl = card_with_header(
            t(locale, "scoreSituationsTitle"),
            div()
                .text_meta()
                .tabular_nums()
                .text_color(p.muted)
                .child(I18n::format(
                    locale,
                    "player-insights",
                    "decisionsCount",
                    &[("count", Param::from(insights.own.decisions as i64))],
                )),
            p,
        )
        .id("player-insights-score-situations")
        .test_support()
        .child(Self::table_header(
            &[
                (t(locale, "group"), None, false),
                ("n", Some(52.0), true),
                (t(locale, "checkerRate"), Some(72.0), true),
                (t(locale, "cubeRate"), Some(72.0), true),
                (t(locale, "lossRate"), Some(72.0), true),
                (last_col_label, Some(66.0), true),
                (t(locale, "blundersCount"), Some(64.0), true),
            ],
            p,
        ));

        for entry in rows {
            let small = entry.own.decisions < SMALL_SAMPLE_THRESHOLD;
            let (metric_txt, metric_col) = match self.ranking_mode {
                RankingMode::Absolute | RankingMode::Rate => (
                    Self::pr_cost_of(entry.own.loss, total_decisions)
                        .map_or_else(|| "—".to_owned(), |v| format_decimal(locale, v, 2, 2)),
                    p.text,
                ),
                RankingMode::Impact => (
                    impact_text(locale, entry.impact),
                    Self::impact_color(entry.impact, p),
                ),
            };
            let blunder_cell = format_int(locale, entry.blunders as i64);

            let focus = InsightFocus::Score(entry.situation);
            let entity = cx.entity().downgrade();
            let row_div = div()
                .id(SharedString::from(format!(
                    "insight-score-{}",
                    entry.situation.label()
                )))
                .test_support()
                .role(gpui_kit::Role::Button)
                .cursor_pointer()
                .aria_selected(self.focus == focus)
                .when(self.focus == focus, |el| el.bg(p.accent.opacity(0.12)))
                .on_click(move |_, _, cx| {
                    let _ = entity.update(cx, |v, cx| v.set_focus(focus, cx));
                })
                .h_flex()
                .w_full()
                .items_center()
                .gap(px(6.0))
                .px(px(8.0))
                .py(px(5.0))
                .border_b_1()
                .border_color(p.border.opacity(0.45))
                .when(small, |el| {
                    let tip: SharedString = t(locale, "smallSampleHint").into();
                    el.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_label()
                        .text_color(if small { p.muted } else { p.text })
                        .child(score_situation_label(locale, entry.situation)),
                )
                .child(
                    div()
                        .w(px(52.0))
                        .flex_none()
                        .text_right()
                        .text_label()
                        .tabular_nums()
                        .text_color(if small {
                            p.muted.opacity(0.65)
                        } else {
                            p.muted
                        })
                        .child(format_int(locale, entry.own.decisions as i64)),
                )
                .child(
                    div()
                        .w(px(72.0))
                        .flex_none()
                        .text_right()
                        .text_label()
                        .tabular_nums()
                        .text_color(p.text)
                        .child(rate_text(locale, entry.own_checker.value())),
                )
                .child(
                    div()
                        .w(px(72.0))
                        .flex_none()
                        .text_right()
                        .text_label()
                        .tabular_nums()
                        .text_color(p.text)
                        .child(rate_text(locale, entry.own_cube.value())),
                )
                .child(
                    div()
                        .w(px(72.0))
                        .flex_none()
                        .text_right()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(if small {
                            p.accent.opacity(0.75)
                        } else {
                            p.accent
                        })
                        .child(rate_text(locale, entry.own.value())),
                )
                .child(
                    div()
                        .w(px(66.0))
                        .flex_none()
                        .text_right()
                        .text_label()
                        .tabular_nums()
                        .text_color(metric_col)
                        .child(metric_txt),
                )
                .child(
                    div()
                        .w(px(64.0))
                        .flex_none()
                        .text_right()
                        .text_label()
                        .tabular_nums()
                        .text_color(if entry.blunders > 0 {
                            p.bad_text
                        } else {
                            p.muted
                        })
                        .child(blunder_cell),
                );
            tbl = tbl.child(row_div);
        }
        Some(tbl.into_any_element())
    }

    fn render_cube(
        &self,
        insights: &PlayerInsights,
        locale: Locale,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let make_point = |tendency: &CubeTendency, color: Hsla, label: String| {
            let doubling = tendency.doubling();
            let taking = tendency.taking();
            (doubling.is_some() || taking.is_some()).then(|| {
                let d_str = doubling.map_or_else(
                    || "—".to_owned(),
                    |v| format_signed_decimal(locale, v, 2, 2),
                );
                let t_str = taking.map_or_else(
                    || "—".to_owned(),
                    |v| format_signed_decimal(locale, v, 2, 2),
                );
                let tip = format!(
                    "{label}: {}",
                    I18n::format(
                        locale,
                        "player-insights",
                        "cubeQuadrantTooltip",
                        &[
                            ("doubling", Param::from(d_str)),
                            ("taking", Param::from(t_str)),
                        ],
                    )
                );
                QuadrantPoint {
                    doubling,
                    taking,
                    color,
                    label,
                    tooltip: Some(tip.into()),
                }
            })
        };

        let mut points: Vec<_> = [
            make_point(
                &insights.opponent_cube_tendency,
                p.muted,
                t(locale, "legendOpponents").to_owned(),
            ),
            make_point(&insights.cube, p.accent, t(locale, "legendOwn").to_owned()),
        ]
        .into_iter()
        .flatten()
        .collect();
        if let (Some(other), Some(choice)) = (&self.compare_insights, &self.compare) {
            points.extend(make_point(
                &other.cube,
                p.warning_text,
                choice.name.to_string(),
            ));
        }

        let fmt_share = |count: &CubeErrorCount| {
            if count.opportunities == 0 {
                return "—".to_owned();
            }
            let errs = count.errors_ge_error as usize;
            let share = errs as f64 / count.opportunities as f64;
            format!(
                "{} ({}/{})",
                format_percent(locale, share, 0),
                errs,
                count.opportunities
            )
        };
        let kind_count = |tendency: &CubeTendency, kind: MistakeKind| match kind {
            MistakeKind::MissedDouble => tendency.missed_doubles,
            MistakeKind::PrematureDouble => tendency.wrong_doubles,
            MistakeKind::WrongTake => tendency.wrong_takes,
            _ => tendency.wrong_passes,
        };

        let has_compare = self.compare.is_some();
        let cmp_col_label: String = self
            .compare
            .as_ref()
            .filter(|_| has_compare)
            .map(|c| c.name.to_string())
            .unwrap_or_else(|| t(locale, "theirShare").to_owned());

        let mut table =
            div()
                .v_flex()
                .flex_1()
                .min_w(px(440.0))
                .gap(px(2.0))
                .child(Self::table_header(
                    &[
                        (t(locale, "cubeError"), None, false),
                        (t(locale, "ownShare"), Some(96.0), true),
                        (&cmp_col_label, Some(96.0), true),
                        (t(locale, "prCostColumn"), Some(64.0), true),
                        (t(locale, "trendDeltaColumn"), Some(48.0), true),
                    ],
                    p,
                ));

        let total_decisions = insights.own.decisions;
        for kind in CUBE_KINDS {
            let own = kind_count(&insights.cube, kind);
            let second_cell = if let Some(other) = &self.compare_insights {
                (fmt_share(&kind_count(&other.cube, kind)), p.warning_text)
            } else if self.compare.is_some() {
                ("—".into(), p.muted)
            } else {
                (
                    fmt_share(&kind_count(&insights.opponent_cube_tendency, kind)),
                    p.muted,
                )
            };
            let pr_cost = Self::pr_cost_of(own.loss, total_decisions);
            let (trend_txt, trend_col) = Self::trend_text_and_color(own.trend_delta, locale, p);

            table = table.child(self.focus_row_with_subtitle(
                SharedString::from(format!("insight-cube-{}", kind_key(kind))),
                InsightFocus::Cube(kind),
                vec![
                    (
                        cube_kind_label(locale, kind).to_owned(),
                        p.text,
                        None,
                        false,
                    ),
                    (fmt_share(&own), p.accent, Some(96.0), true),
                    (second_cell.0, second_cell.1, Some(96.0), true),
                    (
                        pr_cost.map_or_else(|| "—".to_owned(), |v| format_decimal(locale, v, 2, 2)),
                        if own.loss > 0.001 {
                            p.bad_text
                        } else {
                            p.muted
                        },
                        Some(64.0),
                        true,
                    ),
                    (trend_txt, trend_col, Some(48.0), true),
                ],
                None,
                None,
                p,
                cx,
            ));
        }

        // Compact Cube Stages breakdown strip (`initial_double`, `redouble`, `initial_take`, `recube_take`)
        let stages = [
            (
                "initial-double",
                t(locale, "cubeInitialDouble"),
                insights.cube_stages.initial_double,
            ),
            (
                "redouble",
                t(locale, "cubeRedouble"),
                insights.cube_stages.redouble,
            ),
            (
                "initial-take",
                t(locale, "cubeInitialTake"),
                insights.cube_stages.initial_take,
            ),
            (
                "recube-take",
                t(locale, "cubeRecubeTake"),
                insights.cube_stages.recube_take,
            ),
        ];
        let has_stages = stages.iter().any(|(_, _, s)| s.opportunities > 0);
        let stage_entity = cx.entity().downgrade();
        let stage_tile =
            |stage: CubeStage, id_suffix: &str, label: &'static str, s: CubeStageCount| {
                let focus = InsightFocus::Stage(stage);
                let entity = stage_entity.clone();
                let sub = if s.opportunities > 0 {
                    let err_pct = s
                        .error_rate()
                        .map(|r| format_percent(locale, r, 0))
                        .unwrap_or_else(|| "0%".to_owned());
                    Some(SharedString::from(format!(
                        "{err_pct} · {}/{} (n={})",
                        s.errors_ge_error,
                        s.opportunities,
                        format_int(locale, s.opportunities as i64)
                    )))
                } else {
                    None
                };
                figure_with_subtext(
                    label,
                    rate_text(locale, s.rate()),
                    sub,
                    if s.opportunities > 0 { p.text } else { p.muted },
                    p,
                )
                .id(SharedString::from(format!(
                    "insight-cube-stage-{id_suffix}"
                )))
                .test_support()
                .role(gpui_kit::Role::Button)
                .cursor_pointer()
                .aria_selected(self.focus == focus)
                .when(self.focus == focus, |el| el.bg(p.accent.opacity(0.12)))
                .on_click(move |_, _, cx| {
                    let _ = entity.update(cx, |v, cx| v.set_focus(focus, cx));
                })
            };

        card_with_header(
            t(locale, "cube"),
            info_icon_tooltip("player-insights-cube-info", t(locale, "cubeHint"), p),
            p,
        )
        .child(
            div()
                .h_flex()
                .flex_wrap()
                .items_start()
                .gap(px(16.0))
                .child(
                    div()
                        .id("player-insights-cube-quadrant")
                        .test_support()
                        .role(gpui_kit::Role::Group)
                        .aria_label(t(locale, "cube"))
                        .child(if points.is_empty() {
                            note(t(locale, "noCube"), p).into_any_element()
                        } else {
                            cube_quadrant(
                                CubeQuadrantConfig {
                                    id: "player-insights-cube-quadrant-chart".into(),
                                    points,
                                    axis_labels: [
                                        t(locale, "doublesLate").to_owned(),
                                        t(locale, "doublesEarly").to_owned(),
                                        t(locale, "takesTooMuch").to_owned(),
                                        t(locale, "passesTooMuch").to_owned(),
                                    ],
                                    locale,
                                },
                                p,
                                window,
                                cx,
                            )
                            .into_any_element()
                        }),
                )
                .child(table),
        )
        .when(has_stages, |card_el| {
            card_el.child(
                div()
                    .id("player-insights-cube-stages")
                    .test_support()
                    .v_flex()
                    .gap(px(6.0))
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .text_label()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.muted)
                            .child(t(locale, "cubeStagesTitle")),
                    )
                    .child(
                        div().h_flex().flex_wrap().gap(px(8.0)).children(
                            stages.into_iter().zip(CubeStage::ALL).map(
                                |((suffix, label, s), stage)| stage_tile(stage, suffix, label, s),
                            ),
                        ),
                    ),
            )
        })
    }

    fn render_inspector(
        &self,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let thresholds = self
            .insights
            .as_ref()
            .map(|r| r.thresholds)
            .unwrap_or_default();
        let practicable = self.hits.iter().filter(|hit| hit.practicable).count();
        let title = I18n::format(
            locale,
            "player-insights",
            "biggestMistakes",
            &[("group", Param::from(self.focus_label(locale)))],
        );
        let retry = cx.entity().downgrade();
        let clear_ent = cx.entity().downgrade();
        let varied_ent = cx.entity().downgrade();
        let practice_ent = cx.entity().downgrade();
        let deck_ent = cx.entity().downgrade();
        let explore_ent = cx.entity().downgrade();
        let toggle_ent = cx.entity().downgrade();
        let open_ent = cx.entity().downgrade();

        let active_hit = self.hits.get(self.selected_hit_index);
        let has_focus = self.focus != InsightFocus::All;

        let match_count = self
            .hits
            .iter()
            .map(|h| h.position.match_uuid)
            .collect::<std::collections::HashSet<_>>()
            .len();
        let resize = |id: &'static str, label: &'static str, delta: f32| {
            let ent = cx.entity().downgrade();
            ActionButton::new(id)
                .label(label)
                .ghost()
                .palette(p)
                .on_click(move |_, _, cx| {
                    let _ = ent.update(cx, |v, cx| {
                        v.inspector_width = (v.inspector_width + delta).clamp(340., 440.);
                        cx.notify();
                    });
                })
        };
        let keys = cx.entity().downgrade();
        let header = div()
            .v_flex()
            .gap(px(8.0))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .truncate()
                            .text_panel()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(title),
                    )
                    .when(has_focus, |row| {
                        row.child(
                            gpui_kit::base::Button::new("player-insights-clear-focus")
                                .h_flex()
                                .items_center()
                                .gap(px(4.0))
                                .px(px(7.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(p.accent)
                                .bg(p.selected)
                                .text_meta()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.accent)
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    let _ = clear_ent.update(cx, |v, cx| v.clear_focus(cx));
                                })
                                .child(I18n::t(locale, "player-directory", "clearFocus"))
                                .child("×"),
                        )
                    }),
            )
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .when(practicable > 1, |row| {
                        row.child(
                            ActionButton::new("player-practice-varied")
                                .label(t(locale, "varied"))
                                .ghost()
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    let _ =
                                        varied_ent.update(cx, |v, cx| v.practice(true, window, cx));
                                }),
                        )
                    })
                    .when(practicable > 0, |row| {
                        row.child(
                            ActionButton::new("player-insights-practice")
                                .icon(ActionIconName::Cards)
                                .label(I18n::format(
                                    locale,
                                    "player-insights",
                                    "practice",
                                    &[("count", Param::from(practicable as i64))],
                                ))
                                .primary()
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    let _ = practice_ent
                                        .update(cx, |v, cx| v.practice(false, window, cx));
                                }),
                        )
                    })
                    .when(active_hit.is_some(), |row| {
                        row.child(
                            ActionButton::new("player-insights-add-deck")
                                .icon(ActionIconName::Deck)
                                .label(t(locale, "addToDeck"))
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    let _ = deck_ent
                                        .update(cx, |v, cx| v.add_active_hit_to_deck(window, cx));
                                }),
                        )
                    })
                    .child(
                        ActionButton::new("player-insights-explore-positions")
                            .icon(ActionIconName::Open)
                            .label(t(locale, "exploreInPositions"))
                            .ghost()
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                let _ = explore_ent.update(cx, |v, cx| {
                                    let preset = v.build_search_preset();
                                    cx.emit(PlayerDetailEvent::SearchDecisions(preset));
                                });
                            }),
                    ),
            );

        let active_preview = active_hit.map(|hit| {
            let score_pill = if hit.match_length == 0 {
                t(locale, "scoreMoney").to_owned()
            } else if let Some([a, b]) = hit.away {
                format!("{a}a–{b}a")
            } else {
                I18n::match_length(locale, hit.match_length)
            };
            let engine_pill = hit
                .depth
                .clone()
                .filter(|d| !d.trim().is_empty())
                .map(|d| format!("{} · {d}", hit.engine))
                .or_else(|| {
                    hit.plies
                        .map(|plies| format!("{} · {plies}-ply", hit.engine))
                })
                .unwrap_or_else(|| hit.engine.clone());

            let sev = thresholds.classify(hit.equity_loss);
            let sev_style = SeverityStyle::resolve(sev, &p);
            let is_checker = hit.kind == "checker";
            let open_event = hit.to_open_analysis_event();

            let chip = |text: String, fg: Hsla, bg: Hsla, border: Hsla| {
                div()
                    .px(px(6.0))
                    .py(px(1.5))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .text_micro()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(fg)
                    .child(text)
            };

            div()
                .id("player-insights-active-hit")
                .test_support()
                .v_flex()
                .gap(px(8.0))
                .p(px(10.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface_alt)
                // Metadata strip: score, Crawford, cube, game plan, engine/depth
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(4.0))
                        .child(chip(score_pill, p.text, p.surface, p.border))
                        .when(hit.crawford, |row| {
                            row.child(chip(
                                "Crawford".to_owned(),
                                p.warning_text,
                                p.warning_bg,
                                p.warning_border,
                            ))
                        })
                        .child(chip(
                            format!("{}×", hit.cube_value.max(1)),
                            p.muted,
                            p.surface,
                            p.border,
                        ))
                        .child(chip(
                            game_plan_label(locale, hit.game_plan).to_owned(),
                            p.muted,
                            p.surface,
                            p.border,
                        ))
                        .child(chip(engine_pill, p.muted, p.surface, p.border)),
                )
                // Board canvas with pip counts
                .child(
                    div()
                        .id("player-insights-mini-boards")
                        .test_support()
                        .w_full()
                        .h(px(216.0))
                        .child(self.board.clone()),
                )
                // Loss badge + Played/Best arrow toggle + Open match
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap(px(5.0))
                                .px(px(7.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(sev_style.border)
                                .bg(sev_style.bg)
                                .text_meta()
                                .font_weight(FontWeight::SEMIBOLD)
                                .tabular_nums()
                                .text_color(sev_style.fg)
                                .child(format!(
                                    "−{} {}",
                                    format_decimal(locale, hit.equity_loss, 3, 3),
                                    sev_style.symbol
                                )),
                        )
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap(px(4.0))
                                .when(is_checker, |row| {
                                    row.child(
                                        ActionButton::new("player-insights-toggle-played-best")
                                            .icon(ActionIconName::View)
                                            .label(if self.show_best_arrow {
                                                t(locale, "showingBest")
                                            } else {
                                                t(locale, "showingPlayed")
                                            })
                                            .tooltip(t(locale, "togglePlayedBest"))
                                            .active(self.show_best_arrow)
                                            .ghost()
                                            .palette(p)
                                            .on_click(move |_, _, cx| {
                                                let _ = toggle_ent
                                                    .update(cx, |v, cx| v.toggle_played_best(cx));
                                            }),
                                    )
                                })
                                .when_some(open_event, |row, event| {
                                    let ent = open_ent.clone();
                                    row.child(
                                        ActionButton::new("player-insights-open-active")
                                            .icon(ActionIconName::Analysis)
                                            .label(I18n::t(locale, "player-directory", "openMatch"))
                                            .ghost()
                                            .palette(p)
                                            .on_click(move |_, _, cx| {
                                                let ev = event.clone();
                                                let _ = ent.update(cx, |_, cx| {
                                                    cx.emit(PlayerDetailEvent::Workspace(
                                                        Box::new(ev),
                                                    ));
                                                });
                                            }),
                                    )
                                }),
                        ),
                )
                // Played & Best decision lines
                .child(
                    div()
                        .v_flex()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_meta()
                                .text_color(p.text)
                                .truncate()
                                .child(format!(
                                    "{}: {}",
                                    I18n::t(locale, "recurring-mistakes", "played"),
                                    localize_decision(locale, &hit.played)
                                )),
                        )
                        .child(
                            div()
                                .text_meta()
                                .text_color(p.success_text)
                                .truncate()
                                .child(format!(
                                    "{}: {}",
                                    I18n::t(locale, "recurring-mistakes", "best"),
                                    localize_decision(locale, &hit.best)
                                )),
                        ),
                )
        });

        let list_ent = cx.entity().downgrade();
        let mut hit_list = div()
            .id("player-insights-hit-list")
            .test_support()
            .v_flex()
            .flex_1()
            .min_h(px(120.0))
            .overflow_y_scroll()
            .gap(px(2.0));

        for (index, hit) in self.hits.iter().enumerate() {
            let selected = index == self.selected_hit_index;
            let hover_bg = if selected { p.selected } else { p.surface_alt };
            let click_ent = list_ent.clone();
            let sev = SeverityStyle::resolve(thresholds.classify(hit.equity_loss), &p);
            hit_list = hit_list.child(
                gpui_kit::base::Button::new(SharedString::from(format!("insight-hit-row-{index}")))
                    .items_stretch()
                    .aria_selected(selected)
                    .h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(4.0))
                    .border_l_2()
                    .border_color(if selected {
                        p.accent
                    } else {
                        gpui_kit::hsla(0.0, 0.0, 0.0, 0.0)
                    })
                    .when(selected, |b| b.bg(p.selected))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(move |_, _, cx| {
                        let _ = click_ent.update(cx, |v, cx| v.select_hit(index, cx));
                    })
                    .child(
                        div()
                            .w(px(24.0))
                            .flex_none()
                            .text_meta()
                            .tabular_nums()
                            .text_color(p.muted)
                            .child(format!("#{}", index + 1)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .truncate()
                            .text_label()
                            .text_color(p.text)
                            .child(localize_decision(locale, &hit.played)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_meta()
                            .font_weight(FontWeight::SEMIBOLD)
                            .tabular_nums()
                            .text_color(sev.fg)
                            .child(format!(
                                "−{}",
                                format_decimal(locale, hit.equity_loss, 3, 3)
                            )),
                    ),
            );
        }

        div()
            .id("player-insights-inspector")
            .test_support()
            .tab_index(0)
            .on_key_down(move |e: &gpui_kit::KeyDownEvent, window, cx| {
                if e.keystroke.modifiers != Default::default() {
                    return;
                }
                let _ = keys.update(cx, |v, cx| {
                    match e.keystroke.key.as_str() {
                        "down" => v.select_hit(v.selected_hit_index + 1, cx),
                        "up" => v.select_hit(v.selected_hit_index.saturating_sub(1), cx),
                        "escape" => {
                            v.drawer_open = false;
                            window.focus(&v.ranking_focus, cx);
                            v.clear_focus(cx);
                            cx.notify();
                        }
                        "space"
                            if v.hits
                                .get(v.selected_hit_index)
                                .is_some_and(|h| h.kind == "checker") =>
                        {
                            v.toggle_played_best(cx)
                        }
                        "enter" => {
                            if let Some(ev) = v
                                .hits
                                .get(v.selected_hit_index)
                                .and_then(DecisionHitRow::to_open_analysis_event)
                            {
                                cx.emit(PlayerDetailEvent::Workspace(Box::new(ev)));
                            }
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                });
            })
            .v_flex()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .shadow(p.card_shadow())
            .min_w(px(0.0))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(5.))
                    .child(
                        div()
                            .flex_1()
                            .text_meta()
                            .text_color(p.muted)
                            .child(format!(
                                "{} / 20 · {} {}",
                                self.hits.len(),
                                match_count,
                                t(locale, "matchCountLabel")
                            )),
                    )
                    .child(resize("inspector-smaller", "−", -25.))
                    .child(resize("inspector-larger", "+", 25.)),
            )
            .child(header)
            .when_some(self.deck_notice.clone(), |this, notice| {
                this.child(
                    StatusBanner::new("player-insights-deck-notice", BannerKind::Success, notice)
                        .palette(p),
                )
            })
            .when(self.hits_loading && self.hits.is_empty(), |this| {
                this.child(note(I18n::t(locale, "player-directory", "loading"), p))
            })
            .when_some(self.hits_error.clone(), |el, err| {
                el.child(note(err, p)).child(
                    ActionButton::new("retry-insight-hits")
                        .label(t(locale, "retry"))
                        .palette(p)
                        .on_click(move |_, _, cx| {
                            let _ = retry.update(cx, |v, cx| v.load_hits(cx));
                        }),
                )
            })
            .when(
                self.hits_error.is_none() && self.hits.is_empty() && !self.hits_loading,
                |this| this.child(note(t(locale, "noErrors"), p)),
            )
            .when_some(active_preview, |this, preview| this.child(preview))
            .when(!self.hits.is_empty(), |this| this.child(hit_list))
    }
}

fn kind_key(kind: MistakeKind) -> &'static str {
    match kind {
        MistakeKind::MissedDouble => "missed-double",
        MistakeKind::PrematureDouble => "wrong-double",
        MistakeKind::WrongTake => "wrong-take",
        MistakeKind::WrongPass => "wrong-pass",
        MistakeKind::Checker => "checker",
        MistakeKind::UnclassifiedCube => "unclassified",
    }
}

impl Render for PlayerInsightsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let entity = cx.entity().downgrade();
        let analysis_sources = self.insights.as_ref().map(|i| i.analysis_sources);
        let compare_slot = self.compare_slot(locale, p, window, cx);
        let filters = filter_bar(
            FilterBarOptions {
                id: "player-insights-period",
                filter: self.filter,
                databases: &self.databases,
                analysis_sources,
                loading: self.loading || self.compare_loading || self.hits_loading,
                extra_slot: Some(compare_slot),
            },
            locale,
            p,
            window,
            cx,
            move |filter, _, cx| {
                let _ = entity.update(cx, |view, cx| view.on_user_filter_change(filter, cx));
            },
        );

        let wide_split = f32::from(window.viewport_size().width)
            - self.sidebar_width
            - 8.
            - 32.
            - 14.
            - self.inspector_width
            >= MIN_ANALYTICS_WIDTH;
        let root = div()
            .id("player-insights")
            .test_support()
            .v_flex()
            .size_full()
            .min_h(px(0.0))
            .gap(px(12.0))
            .child(filters)
            .child(self.report_actions(wide_split, locale, p, cx))
            .when_some(self.comparison_error.clone(), |el, err| {
                let ent = cx.entity().downgrade();
                el.child(
                    div().h_flex().gap(px(8.)).child(note(err, p)).child(
                        ActionButton::new("retry-comparison")
                            .label(t(locale, "retry"))
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                let _ = ent.update(cx, |v, cx| v.load_compare(false, cx));
                            }),
                    ),
                )
            })
            .when_some(self.error.clone(), |this, error| {
                this.child(
                    StatusBanner::new("player-insights-error", BannerKind::Error, error).palette(p),
                )
            });

        let Some(mut insights) = self.insights.clone() else {
            return root.child(note(
                if self.loading {
                    I18n::t(locale, "player-directory", "loading")
                } else {
                    t(locale, "noMatches")
                },
                p,
            ));
        };

        if insights.own.decisions == 0 {
            return root
                .child(self.render_summary(&insights, locale, p))
                .child(note(t(locale, "noAnalysis"), p));
        }

        self.apply_reference(&mut insights);
        let summary = self.render_summary(&insights, locale, p);
        let hero_row = div()
            .v_flex()
            .gap(px(8.))
            .child(self.render_ranking(&insights, locale, p, cx))
            .when(self.radar_visible, |el| {
                el.child(self.render_radar(&insights, locale, p, window, cx))
            });

        // Row 2: Checker Themes + Coach's Notes side-by-side
        let themes_notes_row = div()
            .h_flex()
            .flex_wrap()
            .items_stretch()
            .gap(px(14.0))
            .child(self.render_themes(&insights, locale, p, cx))
            .child(self.render_notes(&insights, locale, p, cx));

        let score_situations = self.render_score_situations(&insights, locale, p, cx);
        let cube_card = self.render_cube(&insights, locale, p, window, cx);
        let inspector = self.render_inspector(locale, p, cx);

        if wide_split {
            let main_analytics = div()
                .id("player-insights-main-scroll")
                .track_scroll(&self.scroll)
                .test_support()
                .v_flex()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .gap(px(14.0))
                .pr(px(4.0))
                .child(hero_row)
                .child(themes_notes_row)
                .when_some(score_situations, |this, card| this.child(card))
                .child(cube_card);

            root.child(summary).child(
                div()
                    .h_flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .items_stretch()
                    .gap(px(14.0))
                    .child(main_analytics)
                    .child(
                        div()
                            .w(px(self.inspector_width))
                            .min_w(px(340.0))
                            .max_w(px(440.0))
                            .h_full()
                            .min_h(px(0.0))
                            .flex_none()
                            .v_flex()
                            .child(inspector),
                    ),
            )
        } else {
            let close = cx.entity().downgrade();
            root.relative()
                .child(
                    div()
                        .id("player-insights-narrow-scroll")
                        .track_scroll(&self.scroll)
                        .v_flex()
                        .flex_1()
                        .min_h(px(0.0))
                        .overflow_y_scroll()
                        .gap(px(14.0))
                        .child(summary)
                        .child(hero_row)
                        .child(themes_notes_row)
                        .when_some(score_situations, |this, card| this.child(card))
                        .child(cube_card),
                )
                .when(self.drawer_open, |el| {
                    el.child(
                        div()
                            .absolute()
                            .right_0()
                            .top_0()
                            .bottom_0()
                            .w(px(self.inspector_width))
                            .max_w_full()
                            .bg(p.surface)
                            .shadow_lg()
                            .v_flex()
                            .occlude()
                            .child(
                                ActionButton::new("close-player-inspector")
                                    .icon(ActionIconName::Close)
                                    .label(t(locale, "closeInspector"))
                                    .palette(p)
                                    .ghost()
                                    .on_click(move |_, window, cx| {
                                        let _ = close.update(cx, |v, cx| {
                                            v.drawer_open = false;
                                            window.focus(&v.ranking_focus, cx);
                                            cx.notify();
                                        });
                                    }),
                            )
                            .child(inspector),
                    )
                })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configure_app;
    use crate::local_state::LocalUiState;
    use gpui_kit::{WindowOptions, test::TestWindowExt};
    use neondojo::checker_themes::{CheckerTheme, CoachNote};
    use neondojo::game_plan::GamePlan;
    use neondojo::model::Position;
    use neondojo::player_insights::{
        AnalysisSourceMix, CategoryInsight, CubeStageBreakdown, MatchRecord, NoteInsight,
        ScoreSituation, ScoreSituationInsight, ThemeInsight,
    };
    use neondojo::recurring_mistakes::MistakeReference;
    use std::sync::{Arc, Mutex};
    use uuid::Uuid;

    fn rate(decisions: usize, loss: f64) -> Rate {
        Rate { decisions, loss }
    }

    fn sample_insights() -> PlayerInsights {
        let count = |errors, opportunities| CubeErrorCount {
            errors,
            errors_ge_error: errors as u64,
            blunders: 0,
            blunder_loss: 0.0,
            loss: 0.1 * errors as f64,
            opportunities,
            trend_delta: Some(-0.2),
        };
        let tendency = CubeTendency {
            missed_doubles: count(2, 20),
            wrong_doubles: count(1, 10),
            wrong_takes: count(1, 8),
            wrong_passes: count(3, 12),
        };
        PlayerInsights {
            thresholds: Default::default(),
            unrated: vec![uuid::Uuid::new_v4()],
            luck_matches: 0,
            luck_pending: 1,
            record: MatchRecord {
                matches: 4,
                wins: 3,
                losses: 1,
            },
            matches: 4,
            analysed_matches: 3,
            analysis_sources: AnalysisSourceMix::default(),
            own: rate(400, 4.0),
            opponent: rate(400, 5.0),
            own_checker: rate(300, 3.0),
            opponent_checker: rate(300, 4.0),
            own_cube: rate(100, 1.0),
            opponent_cube: rate(100, 1.0),
            errors_ge_error: 20,
            blunders: 5,
            blunder_loss: 1.0,
            blunder_rate: Some(1.25),
            blunder_loss_share: Some(0.25),
            luck_per_match: None,
            categories: InsightCategory::ALL
                .iter()
                .enumerate()
                .map(|(index, &category)| CategoryInsight {
                    category,
                    own: rate(50, 0.4 + 0.1 * index as f64),
                    opponent: rate(50, 0.7),
                    impact: Some(index as f64 * 0.2 - 0.6),
                    errors_ge_error: 3,
                    blunders: 1,
                    blunder_loss: 0.15,
                    trend_delta: Some(if index % 2 == 0 { -0.4 } else { 0.3 }),
                })
                .collect(),
            themes: CheckerTheme::ALL
                .iter()
                .map(|&theme| ThemeInsight {
                    opponent_errors_ge_error: 0,
                    theme,
                    own: rate(5, 0.3),
                    opponent: rate(4, 0.2),
                    impact: Some(0.1),
                    errors_ge_error: 2,
                    blunders: 0,
                    blunder_loss: 0.0,
                    trend_delta: Some(-0.1),
                })
                .collect(),
            notes: CoachNote::ALL
                .iter()
                .map(|&note| NoteInsight {
                    opponent_errors_ge_error: 0,
                    note,
                    own: rate(2, 0.1),
                    opponent: rate(1, 0.05),
                    impact: Some(0.05),
                    errors_ge_error: 1,
                    blunders: 0,
                    blunder_loss: 0.0,
                    trend_delta: None,
                })
                .collect(),
            cube: tendency,
            opponent_cube_tendency: CubeTendency::default(),
            score_situations: vec![
                ScoreSituationInsight {
                    situation: ScoreSituation::Money,
                    own: rate(80, 0.8),
                    opponent: rate(80, 0.9),
                    own_checker: rate(60, 0.6),
                    own_cube: rate(20, 0.2),
                    impact: Some(-0.12),
                    errors_ge_error: 4,
                    blunders: 1,
                    blunder_loss: 0.12,
                },
                ScoreSituationInsight {
                    situation: ScoreSituation::Dmp,
                    own: rate(12, 0.3),
                    opponent: rate(12, 0.2),
                    own_checker: rate(12, 0.3),
                    own_cube: rate(0, 0.0),
                    impact: Some(0.15),
                    errors_ge_error: 2,
                    blunders: 1,
                    blunder_loss: 0.11,
                },
            ],
            cube_stages: CubeStageBreakdown {
                initial_double: CubeStageCount {
                    opportunities: 15,
                    errors: 2,
                    errors_ge_error: 2,
                    blunders: 0,
                    blunder_loss: 0.0,
                    loss: 0.18,
                },
                redouble: CubeStageCount {
                    opportunities: 5,
                    errors: 1,
                    errors_ge_error: 1,
                    blunders: 0,
                    blunder_loss: 0.0,
                    loss: 0.09,
                },
                initial_take: CubeStageCount {
                    opportunities: 10,
                    errors: 2,
                    errors_ge_error: 2,
                    blunders: 1,
                    blunder_loss: 0.12,
                    loss: 0.22,
                },
                recube_take: CubeStageCount::default(),
            },
        }
    }

    fn sample_hit(played: &str, best: &str, loss: f64) -> DecisionHitRow {
        let mut board = vec![0; 26];
        board[1] = -2;
        board[6] = 5;
        board[8] = 3;
        board[12] = -5;
        board[13] = 5;
        board[17] = -3;
        board[19] = -5;
        board[24] = 2;
        let position = Position {
            cube_enabled: Some(true),
            id: Uuid::new_v4(),
            match_uuid: Uuid::new_v4(),
            ordinal: 5,
            game_no: 1,
            ply: 5,
            player: 0,
            dice: vec![6, 1],
            board,
            position_id: "4HPwATDgc/ABMA".into(),
            gnubg_match_id: "cAkAAAAAAAAA".into(),
            notation: played.into(),
        };
        DecisionHitRow {
            reference: MistakeReference {
                game_no: 1,
                decision_no: 5,
                job_id: Some(Uuid::new_v4()),
                imported_analysis_id: None,
            },
            kind: "checker".into(),
            position,
            players: ["Alice".into(), "Bob".into()],
            engine: "NeonGammon".into(),
            plies: Some(3),
            depth: Some("3-ply".into()),
            method: None,
            source: None,
            game_plan: GamePlan::Attacking,
            mistake_kind: Some(MistakeKind::Checker),
            played: played.into(),
            best: best.into(),
            equity_loss: loss,
            match_length: 7,
            away: Some([3, 5]),
            crawford: true,
            cube_value: 2,
            cube_owner: Some(0),
            practicable: true,
            theme: None,
            theme_notes: Vec::new(),
            played_on: None,
        }
    }

    #[gpui_kit::test]
    fn insights_render_all_eight_categories_dual_ranking_and_inspector_hits(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let prefs_log = Arc::new(Mutex::new(Vec::<PlayersPrefUpdate>::new()));
        let search_log = Arc::new(Mutex::new(Vec::<DecisionSearchPreset>::new()));
        let luck_calls = Arc::new(Mutex::new(0usize));
        let prefs_slot = Arc::clone(&prefs_log);
        let search_slot = Arc::clone(&search_log);
        let luck_slot = Arc::clone(&luck_calls);

        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, move |_, cx| {
                let v = cx.new(|cx| {
                    PlayerInsightsView::new(
                        InsightPlayer::Profile(Uuid::new_v4()),
                        Some("Alice".into()),
                        StatsFilter::default(),
                        Vec::new(),
                        vec![CompareChoice {
                            player: InsightPlayer::Virtual(Uuid::new_v4()),
                            name: "Me".into(),
                        }],
                        gpui_kit::ScrollHandle::new(),
                        cx,
                    )
                });
                cx.subscribe(&v, move |_, event: &PlayerDetailEvent, _| match event {
                    PlayerDetailEvent::PrefChanged(update) => {
                        prefs_slot.lock().unwrap().push(update.clone());
                    }
                    PlayerDetailEvent::SearchDecisions(preset) => {
                        search_slot.lock().unwrap().push(preset.clone());
                    }
                    PlayerDetailEvent::StartLuckCalculation => {
                        *luck_slot.lock().unwrap() += 1;
                    }
                    _ => {}
                })
                .detach();
                v
            })
            .unwrap()
        });
        cx.update(|cx| {
            view.update(cx, |view, cx| {
                view.insights = Some(sample_insights());
                view.hits = vec![
                    sample_hit("13/7 8/7", "24/18 13/12", 0.142),
                    sample_hit("8/5 6/5", "13/9", 0.088),
                ];
                view.sync_board(cx);
                view.drawer_open = true;
                cx.notify();
            });
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("toggle-player-radar", cx);
            window.render_frame(cx);
            // Every major section + all 8 categories + Bearoff theme + score situations + cube stages exist.
            for id in [
                "player-insights-radar",
                "player-insights-compare",
                "player-insights-cube-quadrant",
                "player-insights-score-situations",
                "player-insights-cube-stages",
                "player-insights-inspector",
                "insight-theme-hitting",
                "insight-theme-bearoff",
                "insight-cube-wrong-pass",
                "insight-score-money",
                "insight-score-dmp",
                "insight-cube-stage-initial-double",
            ] {
                assert!(window.try_find(id).is_some(), "missing {id}");
            }
            for cat in InsightCategory::ALL {
                let id = format!("insight-category-{cat:?}");
                assert!(window.try_find(id.clone()).is_some(), "missing {id}");
            }

            // Default ranking mode is Absolute; switch to Impact and verify pref event emitted.
            assert_eq!(view.read(cx).ranking_mode, RankingMode::Absolute);
            window
                .within("player-insights-ranking-mode")
                .click(2usize, cx);
            window.render_frame(cx);
            assert_eq!(view.read(cx).ranking_mode, RankingMode::Impact);
            assert!(
                window.try_find("player-insights-ranking-impact").is_some(),
                "impact split should render"
            );

            // Toggle radar scale Capped -> True.
            assert!(view.read(cx).radar_capped);
            window
                .within("player-insights-radar-scale")
                .click(1usize, cx);
            window.render_frame(cx);
            assert!(!view.read(cx).radar_capped);

            let scroll_to = |id: &str, dy: f32, window: &mut Window, cx: &mut gpui_kit::App| {
                for _ in 0..24 {
                    // A partly visible row is not enough: the click lands on its center.
                    let view = window.find("player-insights-main-scroll").bounds();
                    let target = window.find(SharedString::from(id.to_string()));
                    if target.visible() && view.contains(&target.bounds().center()) {
                        return;
                    }
                    window.scroll(
                        "player-insights-main-scroll",
                        gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(dy))),
                        cx,
                    );
                    window.render_frame(cx);
                }
                panic!("could not reach {id} by scrolling the report");
            };
            scroll_to("insight-score-money", -180., window, cx);
            window.click("insight-score-money", cx);
            window.render_frame(cx);
            assert!(matches!(view.read(cx).focus, InsightFocus::Score(_)));
            scroll_to("insight-cube-stage-initial-double", -180., window, cx);
            assert!(view.read(cx).scroll.offset().y < px(0.));
            window.click("insight-cube-stage-initial-double", cx);
            window.render_frame(cx);
            assert_eq!(
                view.read(cx).focus,
                InsightFocus::Stage(CubeStage::InitialDouble)
            );
            let profile = Some(Uuid::new_v4());
            view.update(cx, |v, _| v.filter.rating_profile = profile);
            window.click("save-training", cx);
            window.render_frame(cx);
            assert_eq!(
                view.read(cx).saved.as_ref().unwrap().focus,
                InsightFocus::Stage(CubeStage::InitialDouble)
            );
            view.update(cx, |v, _| v.filter.rating_profile = None);
            window.click("fresh-training", cx);
            window.render_frame(cx);
            assert!(view.read(cx).filter.added_after.is_some());
            assert_eq!(view.read(cx).filter.rating_profile, profile);
            view.update(cx, |v, _| v.filter.rating_profile = None);
            window.click("recall-training", cx);
            window.render_frame(cx);
            assert!(view.read(cx).filter.added_after.is_none());
            assert_eq!(view.read(cx).filter.rating_profile, profile);

            // Click a category to focus & test Clear focus pill.
            scroll_to("insight-category-Taking", 180., window, cx);
            window.click("insight-category-Taking", cx);
            window.render_frame(cx);
            assert_eq!(
                view.read(cx).focus,
                InsightFocus::Category(InsightCategory::Taking)
            );
            window.click("player-insights-explore-positions", cx);
            window.click("player-insights-clear-focus", cx);
            window.render_frame(cx);
            assert_eq!(view.read(cx).focus, InsightFocus::All);

            // Click second hit in inspector list & toggle Played / Best arrow.
            assert_eq!(view.read(cx).selected_hit_index, 0);
            window.click("insight-hit-row-1", cx);
            window.render_frame(cx);
            assert_eq!(view.read(cx).selected_hit_index, 1);
            assert!(!view.read(cx).show_best_arrow);
            window.click("player-insights-toggle-played-best", cx);
            window.render_frame(cx);
            assert!(view.read(cx).show_best_arrow);

            // Inline Calculate luck button emits StartLuckCalculation.
            window.click("player-insights-start-luck", cx);
        })
        .unwrap();

        let prefs = prefs_log.lock().unwrap();
        assert!(prefs.contains(&PlayersPrefUpdate::RankingMode("impact".into())));
        assert!(prefs.contains(&PlayersPrefUpdate::RadarCapped(false)));
        let presets = search_log.lock().unwrap();
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].player_name.as_deref(), Some("Alice"));
        assert_eq!(presets[0].kind, Some(DecisionKind::CubeResponse));
        assert_eq!(presets[0].min_loss, Some(0.));
        assert!(presets[0].report.is_some());
        assert_eq!(*luck_calls.lock().unwrap(), 1);
    }
}
