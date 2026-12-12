//! Players workspace: Master-detail Player Directory & Virtual Profiles.
//!
//! Features:
//! - `VirtualPlayerStrip` at top opening `is_me` ("My player profile") first by default
//! - Search input + sortable player results (`Name`, `Matches`, `Games`) with numbered pagination
//! - Shared detail view for both real players and virtual profiles, with Profile, Stats and
//!   Insights sub-tabs under the header card:
//!   - Profile: Overall / Checker / Cube PR breakdown + `Analyze unrated matches…`
//!     (`StartBulkAnalysis`) and the database-filtered paginated Match List
//!     (`OpenMatchInAnalysis` + clickable opponent)
//!   - Stats (`stats::PlayerStatsView`): record, `PlayerRatingTrendView` charts, results by
//!     match length, rivals (clicking one selects that profile), dice and luck
//!   - Insights (`insights::PlayerInsightsView`): loss rates against the opponents by game
//!     plan, cube side, checker theme and coach's note, the largest errors with Practice, and
//!     another profile overlaid for comparison
//! - Edit Player, Merge Players, and Virtual Profile CRUD dialogs with unsaved-discard
//!   guards and 409 revision-conflict reload recovery.

pub mod dialogs;
mod insight_charts;
mod insight_common;
mod insights;
pub mod rating_trend;
mod stats;
pub mod summary;

use super::scope_picker::database_scope_choices;
use crate::events::{PlayersTab, WorkspaceEvent};
use crate::i18n::{current_locale, format_domain_error, localized_input};
use crate::keybindings::{CTX_TEXT_NAV, NavFirst, NavLast, NavNext, NavPrev};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
pub(crate) use crate::tokio_bridge::{spawn_facade_read, spawn_facade_write};
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::pagination::{
    NumberedSearchPagination, rows_per_page, save_page_size, saved_page_size,
};
use crate::ui::player_aliases::{alias_chips, alias_platform_label};
use crate::ui::table::{
    self,
    ColumnWidth::{Fill, Fixed},
};
use crate::ui::tags::tag_badge;
use crate::ui::text_nav::{RovingStep, TextNavBar, TextNavDensity, TextNavItem, next_roving_index};
use dialogs::{
    is_revision_conflict, open_add_virtual_member_dialog, open_create_virtual_profile_dialog,
    open_delete_virtual_profile_dialog, open_edit_player_dialog, open_merge_player_dialog,
    open_rename_virtual_profile_dialog,
};
use gpui_kit::{
    App, AppContext, BorrowAppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, Hsla, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Subscription, Task,
    TestSupportExt, Window,
    base::StyledExt,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::FluentBuilder,
    px,
};
use insight_common::{PlayerDetailEvent, PlayersPrefUpdate, StatsFilter, insight_player};
use insights::{CompareChoice, PlayerInsightsView};
use neondojo::databases::{Database, DatabaseMatch, LibraryQuery};
use neondojo::player_directory::{
    Country, PlayerDetails, PlayerQuery, PlayerSearchHit, PlayerSort, PlayerSortDirection,
    VirtualPlayerDetails, VirtualPlayerProfile, country_for_code,
};
use neondojo_i18n::{I18n, Locale, Param, format_decimal, format_int, format_pr};
use stats::PlayerStatsView;
use summary::{
    PlayerMatchOutcome, PlayerSelection, choose_initial_selection, resolve_match_perspective,
};
use uuid::Uuid;

fn country_name(locale: Locale, country: Country) -> &'static str {
    match locale {
        Locale::En => country.name_en,
        Locale::De => country.name_de,
    }
}

const DIRECTORY_TABLE_ID: &str = "player-directory";
const MATCHES_TABLE_ID: &str = "player-matches-table";

#[derive(Clone)]
enum SelectedDetails {
    Real(PlayerDetails),
    Virtual(VirtualPlayerDetails),
}

impl SelectedDetails {
    fn rating_history(&self) -> &[neondojo::player_directory::PlayerRatingPoint] {
        match self {
            Self::Real(details) => &details.rating_history,
            Self::Virtual(details) => &details.rating_history,
        }
    }

    fn compare_choice(&self) -> CompareChoice {
        match self {
            Self::Real(details) => CompareChoice {
                player: insight_player(PlayerSelection::Real(details.profile.id)),
                name: details.profile.display_name.clone().into(),
            },
            Self::Virtual(details) => CompareChoice {
                player: insight_player(PlayerSelection::Virtual(details.profile.id)),
                name: details.profile.name.clone().into(),
            },
        }
    }
}

/// Sub-tabs of the player detail pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailTab {
    Profile,
    Stats,
    Insights,
}

impl DetailTab {
    const ALL: [Self; 3] = [Self::Profile, Self::Stats, Self::Insights];

    fn id(self) -> &'static str {
        match self {
            Self::Profile => "profile",
            Self::Stats => "stats",
            Self::Insights => "insights",
        }
    }

    fn label(self, locale: Locale) -> &'static str {
        I18n::t(
            locale,
            "player-insights",
            match self {
                Self::Profile => "tabProfile",
                Self::Stats => "tabStats",
                Self::Insights => "tabInsights",
            },
        )
    }
}

impl From<PlayersTab> for DetailTab {
    fn from(tab: PlayersTab) -> Self {
        match tab {
            PlayersTab::Profile => Self::Profile,
            PlayersTab::Stats => Self::Stats,
            PlayersTab::Insights => Self::Insights,
        }
    }
}

impl From<DetailTab> for PlayersTab {
    fn from(tab: DetailTab) -> Self {
        match tab {
            DetailTab::Profile => Self::Profile,
            DetailTab::Stats => Self::Stats,
            DetailTab::Insights => Self::Insights,
        }
    }
}

/// Profiles opened in this session, offered for comparison in Insights.
const RECENT_PROFILES: usize = 12;

/// Master-detail Players workspace.
pub struct PlayersWorkspace {
    visible: bool,
    initialized: bool,
    dirty: bool,
    focus_handle: FocusHandle,
    // Virtual profile strip
    virtuals: Vec<VirtualPlayerProfile>,
    virtuals_loading: bool,
    // Left player directory search + list
    search_input: Entity<InputState>,
    sort: PlayerSort,
    direction: PlayerSortDirection,
    players_page: usize,
    players_page_size: usize,
    players_total: i64,
    players: Vec<PlayerSearchHit>,
    players_loading: bool,
    list_focus: FocusHandle,
    // Selected detail state
    selection: Option<PlayerSelection>,
    details: Option<SelectedDetails>,
    details_loading: bool,
    rated_matches: usize,
    detail_scroll: ScrollHandle,
    detail_tab: DetailTab,
    insight_filter: StatsFilter,
    stats_view: Option<(Entity<PlayerStatsView>, Subscription)>,
    insights_view: Option<(Entity<PlayerInsightsView>, Subscription)>,
    recent_profiles: Vec<CompareChoice>,
    // Matches & Opponent Breakdown
    databases: Vec<Database>,
    selected_database_id: Option<Uuid>,
    matches_page: usize,
    matches_page_size: usize,
    matches_total: i64,
    matches: Vec<DatabaseMatch>,
    matches_loading: bool,
    // Bulk analyze & member remove actions
    analyzing_unrated: bool,
    removing_member: Option<Uuid>,
    status_notice: Option<SharedString>,
    error_message: Option<SharedString>,
    conflict_message: Option<SharedString>,
    // Background task handles
    _subs: Vec<Subscription>,
    _virtuals_task: Option<Task<()>>,
    _players_task: Option<Task<()>>,
    _details_task: Option<Task<()>>,
    _matches_task: Option<Task<()>>,
    _analyze_unrated_task: Option<Task<()>>,
    _remove_member_task: Option<Task<()>>,
}

impl PlayersWorkspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input = localized_input("player-directory", "searchHint", window, cx);

        let sub = cx.subscribe(&search_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.players_page = 1;
                this.load_players(cx);
            }
        });

        let (sort, direction) = table::Layout::new(DIRECTORY_TABLE_ID, cx).sort().map_or(
            (PlayerSort::Matches, PlayerSortDirection::Desc),
            |(column, descending)| {
                let sort = match column {
                    0 => PlayerSort::Name,
                    2 => PlayerSort::Games,
                    _ => PlayerSort::Matches,
                };
                let direction = if descending {
                    PlayerSortDirection::Desc
                } else {
                    PlayerSortDirection::Asc
                };
                (sort, direction)
            },
        );
        let mut ws = Self {
            visible: true,
            initialized: false,
            dirty: false,
            focus_handle: cx.focus_handle(),
            virtuals: Vec::new(),
            virtuals_loading: false,
            search_input,
            sort,
            direction,
            players_page: 1,
            players_page_size: saved_page_size(DIRECTORY_TABLE_ID, cx),
            players_total: 0,
            players: Vec::new(),
            players_loading: false,
            list_focus: cx.focus_handle(),
            selection: None,
            details: None,
            details_loading: false,
            rated_matches: 0,
            detail_scroll: ScrollHandle::new(),
            detail_tab: DetailTab::Profile,
            insight_filter: StatsFilter::default(),
            stats_view: None,
            insights_view: None,
            recent_profiles: Vec::new(),
            databases: Vec::new(),
            selected_database_id: None,
            matches_page: 1,
            matches_page_size: saved_page_size(MATCHES_TABLE_ID, cx),
            matches_total: 0,
            matches: Vec::new(),
            matches_loading: false,
            analyzing_unrated: false,
            removing_member: None,
            status_notice: None,
            error_message: None,
            conflict_message: None,
            _subs: vec![sub],
            _virtuals_task: None,
            _players_task: None,
            _details_task: None,
            _matches_task: None,
            _analyze_unrated_task: None,
            _remove_member_task: None,
        };
        ws.reload_directory(cx);
        ws
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if visible {
            let was_dirty = std::mem::take(&mut self.dirty);
            self.reload_directory(cx);
            if was_dirty && self.selection.is_some() {
                self.load_selected_details(cx);
                self.load_selected_matches(cx);
                self.stats_view = None;
                self.insights_view = None;
                self.sync_tab_views(cx);
            } else {
                self.sync_stats_active(cx);
            }
        } else {
            self.sync_stats_active(cx);
        }
        cx.notify();
    }

    fn sync_stats_active(&self, cx: &mut Context<Self>) {
        let active = self.visible && self.detail_tab == DetailTab::Stats;
        if let Some((view, _)) = &self.stats_view {
            view.update(cx, |view, cx| view.set_active(active, cx));
        }
    }

    /// Refreshes the directory and selected player immediately when visible, or
    /// marks the workspace dirty so the next visit reloads fresh data.
    pub fn mark_dirty_or_refresh(&mut self, cx: &mut Context<Self>) {
        if self.visible {
            self.dirty = false;
            self.reload_directory(cx);
            if self.selection.is_some() {
                self.load_selected_details(cx);
                self.load_selected_matches(cx);
                self.stats_view = None;
                self.insights_view = None;
                self.sync_tab_views(cx);
            }
            cx.notify();
        } else {
            self.dirty = true;
        }
    }

    /// Selects a real or virtual player profile and optionally switches to a detail tab.
    pub fn open_player_selection(
        &mut self,
        selection: PlayerSelection,
        tab: Option<PlayersTab>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_entry(selection, cx);
        if let Some(tab) = tab {
            self.set_detail_tab(tab.into(), cx);
        }
    }

    /// Navigates backward in the Players selection history (stub wired for AppShell).
    pub fn navigate_back(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    /// Navigates forward in the Players selection history (stub wired for AppShell).
    pub fn navigate_forward(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    /// Focuses the primary player directory search input (`⌘F`).
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_input
            .update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn current_selection(&self) -> Option<PlayerSelection> {
        self.selection
    }

    fn handle_list_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.players.is_empty() {
            return;
        }
        let current = match self.selection {
            Some(PlayerSelection::Real(pid)) => self
                .players
                .iter()
                .position(|hit| hit.profile.id == pid)
                .unwrap_or(0),
            _ => 0,
        };
        match event.keystroke.key.as_str() {
            "up" => {
                let next = current.saturating_sub(1);
                let pid = self.players[next].profile.id;
                self.select_entry(PlayerSelection::Real(pid), cx);
                cx.stop_propagation();
            }
            "down" => {
                let next = (current + 1).min(self.players.len() - 1);
                let pid = self.players[next].profile.id;
                self.select_entry(PlayerSelection::Real(pid), cx);
                cx.stop_propagation();
            }
            "home" => {
                let pid = self.players[0].profile.id;
                self.select_entry(PlayerSelection::Real(pid), cx);
                cx.stop_propagation();
            }
            "end" => {
                let pid = self.players[self.players.len() - 1].profile.id;
                self.select_entry(PlayerSelection::Real(pid), cx);
                cx.stop_propagation();
            }
            "enter" => {
                if let Some(hit) = self.players.get(current) {
                    let pid = hit.profile.id;
                    self.select_entry(PlayerSelection::Real(pid), cx);
                    cx.stop_propagation();
                }
            }
            _ => {}
        }
    }

    fn reload_directory(&mut self, cx: &mut Context<Self>) {
        self.load_virtuals_and_databases(cx);
        self.load_players(cx);
    }

    fn load_virtuals_and_databases(&mut self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let Some(read_task) = spawn_facade_read(cx, move |facade| async move {
            let vps = facade.list_virtual_profiles().await;
            let dbs = facade.list_databases().await;
            (vps, dbs)
        }) else {
            return;
        };
        self.virtuals_loading = true;
        cx.notify();

        self._virtuals_task = Some(cx.spawn(async move |this, cx| {
            let Ok((vps_res, dbs_res)) = read_task.await else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                ws.virtuals_loading = false;
                if let Ok(dbs) = dbs_res {
                    ws.databases = dbs;
                    if let Some((view, _)) = &ws.stats_view {
                        let dbs_clone = ws.databases.clone();
                        view.update(cx, |view, cx| view.set_databases(dbs_clone, cx));
                    }
                }
                match vps_res {
                    Ok(list) => {
                        ws.virtuals = list.items;
                        ws.sync_tab_views(cx);
                        if !ws.initialized {
                            ws.initialized = true;
                            if ws.selection.is_none()
                                && let Some(initial) = choose_initial_selection(&ws.virtuals)
                            {
                                ws.select_entry(initial, cx);
                                return;
                            }
                        }
                    }
                    Err(err) => {
                        ws.error_message = Some(format_domain_error(locale, &err).into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn load_players(&mut self, cx: &mut Context<Self>) {
        let q_raw = self.search_input.read(cx).value().trim().to_string();
        let query = PlayerQuery {
            q: (!q_raw.is_empty()).then_some(q_raw),
            after: None,
            sort: self.sort,
            direction: Some(self.direction),
            exclude_id: None,
            page: Some(self.players_page as i64),
            limit: Some(self.players_page_size as i64),
        };
        let locale = current_locale(cx);
        let Some(read_task) =
            spawn_facade_read(
                cx,
                move |facade| async move { facade.list_players(query).await },
            )
        else {
            return;
        };
        self.players_loading = true;
        cx.notify();

        self._players_task = Some(cx.spawn(async move |this, cx| {
            let Ok(res) = read_task.await else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                ws.players_loading = false;
                match res {
                    Ok(page) => {
                        ws.players_total = page.total.unwrap_or(page.items.len() as i64);
                        ws.players = page.items;
                        // If no virtual profile was selected by default, pick the first real player.
                        if ws.selection.is_none()
                            && !ws.virtuals_loading
                            && let Some(first) = ws.players.first()
                        {
                            ws.select_entry(PlayerSelection::Real(first.profile.id), cx);
                            return;
                        }
                    }
                    Err(err) => {
                        ws.error_message = Some(format_domain_error(locale, &err).into());
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn select_entry(&mut self, selection: PlayerSelection, cx: &mut Context<Self>) {
        if self.selection != Some(selection) {
            self.detail_scroll.set_offset(Default::default());
            self.details = None;
            self.matches.clear();
            self.matches_total = 0;
        }
        self.selection = Some(selection);
        self.selected_database_id = None;
        self.matches_page = 1;
        self.status_notice = None;
        self.conflict_message = None;
        self.load_selected_details(cx);
        self.load_selected_matches(cx);
        self.sync_tab_views(cx);
        cx.notify();
    }

    /// Shows one detail sub-tab, creating its view for the selected player.
    pub fn set_detail_tab(&mut self, tab: DetailTab, cx: &mut Context<Self>) {
        if self.detail_tab != tab {
            self.detail_tab = tab;
            self.detail_scroll.set_offset(Default::default());
            self.sync_tab_views(cx);
            cx.notify();
        }
    }

    fn step_detail_tab(&mut self, step: RovingStep, cx: &mut Context<Self>) {
        let index = DetailTab::ALL
            .iter()
            .position(|&tab| tab == self.detail_tab)
            .unwrap_or(0);
        if let Some(next) = next_roving_index(&[false; 3], index, step) {
            self.set_detail_tab(DetailTab::ALL[next], cx);
        }
    }

    /// Virtual profiles and the profiles opened in this session, without
    /// the selected one.
    fn compare_choices(&self) -> Vec<CompareChoice> {
        let current = self.selection.map(insight_player);
        let virtuals = self.virtuals.iter().map(|profile| CompareChoice {
            player: insight_player(PlayerSelection::Virtual(profile.id)),
            name: profile.name.clone().into(),
        });
        let mut choices: Vec<CompareChoice> = Vec::new();
        for choice in virtuals.chain(self.recent_profiles.iter().cloned()) {
            if Some(choice.player) != current
                && !choices.iter().any(|other| other.player == choice.player)
            {
                choices.push(choice);
            }
        }
        choices
    }

    fn reset_tab_views(&mut self) {
        self.stats_view = None;
        self.insights_view = None;
    }

    /// Drops the Stats and Insights views of another player and creates the
    /// open tab's view for the selected one.
    fn sync_tab_views(&mut self, cx: &mut Context<Self>) {
        let Some(selection) = self.selection else {
            self.reset_tab_views();
            return;
        };
        let player = insight_player(selection);
        if self
            .stats_view
            .as_ref()
            .is_some_and(|(view, _)| view.read(cx).player() != player)
        {
            self.stats_view = None;
        }
        if self
            .insights_view
            .as_ref()
            .is_some_and(|(view, _)| view.read(cx).player() != player)
        {
            self.insights_view = None;
        }
        let filter = self.insight_filter;
        match self.detail_tab {
            DetailTab::Stats if self.stats_view.is_none() => {
                let history = self
                    .details
                    .as_ref()
                    .map(|details| details.rating_history().to_vec())
                    .unwrap_or_default();
                let databases = self.databases.clone();
                let view =
                    cx.new(|cx| PlayerStatsView::new(player, history, filter, databases, cx));
                let sub = cx.subscribe(&view, |ws, _, event, cx| ws.on_detail_event(event, cx));
                self.stats_view = Some((view, sub));
            }
            DetailTab::Insights if self.insights_view.is_none() => {
                let choices = self.compare_choices();
                let view = cx.new(|cx| PlayerInsightsView::new(player, filter, choices, cx));
                let sub = cx.subscribe(&view, |ws, _, event, cx| ws.on_detail_event(event, cx));
                self.insights_view = Some((view, sub));
            }
            _ => {}
        }
        self.sync_stats_active(cx);
        if let Some((view, _)) = &self.insights_view {
            let choices = self.compare_choices();
            view.update(cx, |view, cx| view.set_compare_choices(choices, cx));
        }
    }

    fn on_detail_event(&mut self, event: &PlayerDetailEvent, cx: &mut Context<Self>) {
        match event {
            PlayerDetailEvent::OpenPlayer(selection) => self.select_entry(*selection, cx),
            PlayerDetailEvent::OpenMatch(match_id) => {
                cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                    match_id: *match_id,
                    game_no: None,
                    position_id: None,
                    decision_no: None,
                });
            }
            PlayerDetailEvent::CompareWith(_) => {
                self.set_detail_tab(DetailTab::Insights, cx);
            }
            PlayerDetailEvent::AnalyzeUnrated => {
                self.start_analyze_unrated(cx);
            }
            PlayerDetailEvent::SearchDecisions(preset) => {
                cx.emit(WorkspaceEvent::SearchDecisions(preset.clone()));
            }
            PlayerDetailEvent::StartLuckCalculation => {
                if let Some((view, _)) = &self.stats_view {
                    view.update(cx, |view, cx| view.start_luck_calculation(cx));
                }
            }
            PlayerDetailEvent::PrefChanged(update) => {
                if cx.has_global::<crate::local_state::LocalUiState>() {
                    cx.update_global::<crate::local_state::LocalUiState, _>(|state, _| {
                        match update {
                            PlayersPrefUpdate::DicePhase(v) => state.players.dice_phase = v.clone(),
                            PlayersPrefUpdate::LuckMode(v) => state.players.luck_mode = v.clone(),
                            PlayersPrefUpdate::RankingMode(v) => {
                                state.players.ranking_mode = v.clone()
                            }
                            PlayersPrefUpdate::RadarCapped(v) => state.players.radar_capped = *v,
                        }
                        #[cfg(not(test))]
                        state.save_debounced(crate::local_state::LocalUiState::default_path());
                    });
                }
            }
            PlayerDetailEvent::Workspace(event) => cx.emit((**event).clone()),
            PlayerDetailEvent::FilterChanged(filter) => {
                self.insight_filter = *filter;
                if let Some((view, _)) = &self.stats_view {
                    view.update(cx, |view, cx| view.set_filter(*filter, cx));
                }
                if self.detail_tab != DetailTab::Insights {
                    self.insights_view = None;
                }
            }
        }
    }

    fn select_opponent(
        &mut self,
        opponent_id: Option<Uuid>,
        opponent_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = opponent_id {
            self.select_entry(PlayerSelection::Real(id), cx);
            return;
        }
        // Fallback when an uncatalogued opponent row is clicked: filter search input by name.
        self.search_input
            .update(cx, |inp, cx| inp.set_value(opponent_name, window, cx));
        self.players_page = 1;
        self.load_players(cx);
    }

    fn toggle_sort(&mut self, sort: PlayerSort, cx: &mut Context<Self>) {
        if self.sort == sort {
            self.direction = match self.direction {
                PlayerSortDirection::Asc => PlayerSortDirection::Desc,
                PlayerSortDirection::Desc => PlayerSortDirection::Asc,
            };
        } else {
            self.sort = sort;
            self.direction = match sort {
                PlayerSort::Name => PlayerSortDirection::Asc,
                PlayerSort::Matches | PlayerSort::Games => PlayerSortDirection::Desc,
            };
        }
        let column = match self.sort {
            PlayerSort::Name => "0",
            PlayerSort::Matches => "1",
            PlayerSort::Games => "2",
        };
        table::update_preferences("player-directory", cx, |prefs| {
            prefs.sort = Some(crate::local_state::TableSort::new(
                column,
                self.direction == PlayerSortDirection::Desc,
            ));
        });
        self.players_page = 1;
        self.load_players(cx);
        cx.notify();
    }

    fn load_selected_details(&mut self, cx: &mut Context<Self>) {
        let Some(selection) = self.selection else {
            self.details = None;
            self.reset_tab_views();
            return;
        };
        let locale = current_locale(cx);
        let Some(read_task) = spawn_facade_read(cx, move |facade| async move {
            match selection {
                PlayerSelection::Real(id) => facade
                    .get_player_summary(id)
                    .await
                    .map(SelectedDetails::Real),
                PlayerSelection::Virtual(id) => facade
                    .get_virtual_profile(id)
                    .await
                    .map(SelectedDetails::Virtual),
            }
        }) else {
            return;
        };
        self.details_loading = true;
        self.error_message = None;
        cx.notify();

        self._details_task = Some(cx.spawn(async move |this, cx| {
            let Ok(res) = read_task.await else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                ws.details_loading = false;
                match res {
                    Ok(det) => {
                        ws.update_rating_views(&det, cx);
                        ws.details = Some(det);
                    }
                    Err(err) => {
                        ws.error_message = Some(format_domain_error(locale, &err).into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn update_rating_views(&mut self, details: &SelectedDetails, cx: &mut Context<Self>) {
        let history = details.rating_history();
        self.rated_matches = history
            .iter()
            .map(|point| point.match_id)
            .collect::<std::collections::HashSet<_>>()
            .len();
        let choice = details.compare_choice();
        self.recent_profiles
            .retain(|other| other.player != choice.player);
        self.recent_profiles.insert(0, choice);
        self.recent_profiles.truncate(RECENT_PROFILES);
        if let Some((view, _)) = &self.stats_view {
            let history = history.to_vec();
            view.update(cx, |view, cx| view.set_history(history, cx));
        }
    }

    fn load_selected_matches(&mut self, cx: &mut Context<Self>) {
        let Some(selection) = self.selection else {
            self.matches.clear();
            self.matches_total = 0;
            return;
        };
        let (sort, descending) = table::Layout::new(MATCHES_TABLE_ID, cx)
            .sort()
            .unwrap_or((0, true));
        let sort = [
            "played_at",
            "opponent",
            "match_length",
            "player_score",
            "player_pr",
        ]
        .get(sort)
        .copied()
        .unwrap_or("played_at");
        let mut query = LibraryQuery {
            database_id: self.selected_database_id,
            sort: Some(sort.to_owned()),
            direction: Some(if descending { "desc" } else { "asc" }.to_owned()),
            page: Some(self.matches_page as i64),
            limit: Some(self.matches_page_size as i64),
            ..Default::default()
        };
        match selection {
            PlayerSelection::Real(id) => query.player_id = Some(id),
            PlayerSelection::Virtual(id) => query.virtual_player_id = Some(id),
        }

        let locale = current_locale(cx);
        let Some(read_task) = spawn_facade_read(cx, move |facade| async move {
            facade.search_matches(query).await
        }) else {
            return;
        };
        self.matches_loading = true;
        cx.notify();

        self._matches_task = Some(cx.spawn(async move |this, cx| {
            let Ok(res) = read_task.await else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                ws.matches_loading = false;
                match res {
                    Ok(page) => {
                        ws.matches_total = page.total.unwrap_or(page.items.len() as i64);
                        ws.matches = page.items;
                    }
                    Err(err) => {
                        ws.error_message = Some(format_domain_error(locale, &err).into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn start_analyze_unrated(&mut self, cx: &mut Context<Self>) {
        let Some(selection) = self.selection else {
            return;
        };
        if self.analyzing_unrated {
            return;
        }
        let locale = current_locale(cx);
        let (player_id, virtual_profile) = match selection {
            PlayerSelection::Real(id) => (id, false),
            PlayerSelection::Virtual(id) => (id, true),
        };
        let Some(read_task) = spawn_facade_read(cx, move |facade| async move {
            facade.unrated_match_ids(player_id, virtual_profile).await
        }) else {
            return;
        };

        self.analyzing_unrated = true;
        self.status_notice = None;
        self.error_message = None;
        cx.notify();

        self._analyze_unrated_task = Some(cx.spawn(async move |this, cx| {
            let Ok(res) = read_task.await else {
                let _ = this.update(cx, |ws, cx| {
                    ws.analyzing_unrated = false;
                    cx.notify();
                });
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                ws.analyzing_unrated = false;
                match res {
                    Ok(match_ids) if match_ids.is_empty() => {
                        ws.status_notice =
                            Some(I18n::t(locale, "player-directory", "nothingToAnalyze").into());
                    }
                    Ok(match_ids) => {
                        cx.emit(WorkspaceEvent::StartBulkAnalysis { match_ids });
                    }
                    Err(err) => {
                        ws.error_message = Some(format_domain_error(locale, &err).into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn remove_virtual_member(
        &mut self,
        vp_id: Uuid,
        profile_id: Uuid,
        version: i64,
        cx: &mut Context<Self>,
    ) {
        if self.removing_member.is_some() {
            return;
        }
        let locale = current_locale(cx);
        let Some(write_task) = spawn_facade_write(cx, move |facade| async move {
            facade
                .remove_virtual_member(vp_id, profile_id, version)
                .await
        }) else {
            return;
        };
        self.removing_member = Some(profile_id);
        self.conflict_message = None;
        self.error_message = None;
        cx.notify();

        self._remove_member_task = Some(cx.spawn(async move |this, cx| {
            let res = write_task.await;
            let _ = this.update(cx, |ws, cx| {
                ws.removing_member = None;
                match res {
                    Ok(Ok(updated)) => {
                        ws.on_virtual_profile_saved(updated, cx);
                    }
                    Ok(Err(err)) => {
                        let msg: SharedString = format_domain_error(locale, &err).into();
                        if is_revision_conflict(&err) {
                            ws.conflict_message = Some(msg);
                        } else {
                            ws.error_message = Some(msg);
                        }
                    }
                    Err(err) => {
                        ws.error_message = Some(err.to_string().into());
                    }
                }
                cx.notify();
            });
        }));
    }

    // Callbacks invoked by child modals on successful mutations
    pub(crate) fn on_player_updated(&mut self, details: PlayerDetails, cx: &mut Context<Self>) {
        let sel = PlayerSelection::Real(details.profile.id);
        self.selection = Some(sel);
        let wrapped = SelectedDetails::Real(details);
        self.reset_tab_views();
        self.update_rating_views(&wrapped, cx);
        self.details = Some(wrapped);
        self.sync_tab_views(cx);
        self.load_players(cx);
        self.load_virtuals_and_databases(cx);
        cx.notify();
    }

    pub(crate) fn on_player_merged(&mut self, details: PlayerDetails, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        self.status_notice = Some(I18n::t(locale, "player-directory", "merged").into());
        self.on_player_updated(details, cx);
        self.load_selected_matches(cx);
    }

    pub(crate) fn on_virtual_profile_saved(
        &mut self,
        details: VirtualPlayerDetails,
        cx: &mut Context<Self>,
    ) {
        self.selection = Some(PlayerSelection::Virtual(details.profile.id));
        let wrapped = SelectedDetails::Virtual(details);
        self.reset_tab_views();
        self.update_rating_views(&wrapped, cx);
        self.details = Some(wrapped);
        self.sync_tab_views(cx);
        self.load_virtuals_and_databases(cx);
        self.load_players(cx);
        self.load_selected_matches(cx);
        cx.notify();
    }

    pub(crate) fn on_virtual_profile_deleted(&mut self, deleted_id: Uuid, cx: &mut Context<Self>) {
        if self.selection == Some(PlayerSelection::Virtual(deleted_id)) {
            self.selection = None;
            self.details = None;
            self.reset_tab_views();
            self.matches.clear();
        }
        self.virtuals.retain(|v| v.id != deleted_id);
        if self.selection.is_none()
            && let Some(next) = choose_initial_selection(&self.virtuals)
        {
            self.select_entry(next, cx);
        }
        self.load_virtuals_and_databases(cx);
        self.load_players(cx);
        cx.notify();
    }

    fn render_virtual_strip(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity().clone();
        let create_ent = entity.clone();

        let mut cards = div().h_flex().items_center().gap(px(8.0)).flex_wrap();
        if self.virtuals.is_empty() {
            cards = cards.child(div().text_meta().text_color(p.muted).child(I18n::t(
                locale,
                "virtual-player",
                "empty",
            )));
        } else {
            for vp in &self.virtuals {
                let id = vp.id;
                let selected = self.selection == Some(PlayerSelection::Virtual(id));
                let ent = entity.clone();
                cards = cards.child(
                    gpui_kit::base::Button::new(SharedString::from(format!(
                        "virtual-profile-pill-{id}"
                    )))
                    .aria_selected(selected)
                    .h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(if selected { p.accent } else { p.border })
                    .bg(if selected { p.selected } else { p.surface_alt })
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        ent.update(cx, |ws, cx| {
                            ws.select_entry(PlayerSelection::Virtual(id), cx);
                        });
                    })
                    .child(
                        div()
                            .text_label()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(vp.name.clone()),
                    )
                    .when(vp.is_me, |this| {
                        this.child(
                            div()
                                .text_micro()
                                .font_weight(FontWeight::SEMIBOLD)
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(p.accent)
                                .text_color(p.accent_text)
                                .child(I18n::t(locale, "virtual-player", "me")),
                        )
                    })
                    .child(
                        div()
                            .text_meta()
                            .tabular_nums()
                            .text_color(p.muted)
                            .child(format!(
                                "{} · {}",
                                I18n::format(
                                    locale,
                                    "virtual-player",
                                    "memberCount",
                                    &[("count", Param::from(vp.member_count))],
                                ),
                                I18n::format(
                                    locale,
                                    "virtual-player",
                                    "matchCount",
                                    &[("count", Param::from(vp.match_count))],
                                )
                            )),
                    ),
                );
            }
        }

        div()
            .id("virtual-player-strip")
            .test_support()
            .h_flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .flex_wrap()
            .px(px(16.0))
            .py(px(10.0))
            .border_b_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(10.0))
                    .flex_wrap()
                    .child(
                        div()
                            .text_label()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.muted)
                            .child(I18n::t(locale, "virtual-player", "title")),
                    )
                    .child(cards),
            )
            .child(
                ActionButton::new("virtual-profile-create-btn")
                    .icon(ActionIconName::Add)
                    .label(I18n::t(locale, "virtual-player", "create"))
                    .palette(p)
                    .on_click(move |_, window, cx| {
                        open_create_virtual_profile_dialog(create_ent.clone(), window, cx);
                    }),
            )
    }

    fn render_master_list(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity().clone();
        let last_page = (self.players_total.max(0) as usize)
            .div_ceil(self.players_page_size)
            .max(1);

        let sort_btn = |id: &'static str, sort: PlayerSort, label_key: &'static str| {
            let active = self.sort == sort;
            let arrow = if active {
                if self.direction == PlayerSortDirection::Asc {
                    " ↑"
                } else {
                    " ↓"
                }
            } else {
                ""
            };
            let ent = entity.clone();
            ActionButton::new(id)
                .label(format!(
                    "{}{arrow}",
                    I18n::t(locale, "player-directory", label_key)
                ))
                .active(active)
                .ghost()
                .palette(p)
                .on_click(move |_, _, cx| {
                    ent.update(cx, |ws, cx| ws.toggle_sort(sort, cx));
                })
        };

        let mut rows = div()
            .id("players-results-list")
            .role(gpui_kit::accesskit::Role::List)
            .aria_label(I18n::t(locale, "player-directory", "title"))
            .track_focus(&self.list_focus.clone().tab_stop(true))
            .tab_index(0)
            .rounded(px(6.0))
            .border_1()
            .border_color(gpui_kit::hsla(0.0, 0.0, 0.0, 0.0))
            .focus_visible(move |s| s.border_2().border_color(p.accent))
            .on_key_down(cx.listener(Self::handle_list_key_down))
            .v_flex()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .gap(px(4.0))
            .p(px(8.0));

        if self.players_loading && self.players.is_empty() {
            rows = rows.child(
                div()
                    .p(px(12.0))
                    .text_body()
                    .text_color(p.muted)
                    .child(I18n::t(locale, "player-directory", "loading")),
            );
        } else if self.players.is_empty() {
            rows = rows.child(
                div()
                    .p(px(12.0))
                    .text_body()
                    .text_color(p.muted)
                    .child(I18n::t(locale, "player-directory", "empty")),
            );
        } else {
            for hit in &self.players {
                let pid = hit.profile.id;
                let selected = self.selection == Some(PlayerSelection::Real(pid));
                let ent = entity.clone();
                let sub_meta = if let Some(alias) = &hit.matching_alias {
                    Some(format!(
                        "{}: {} ({})",
                        I18n::t(locale, "player-directory", "matchedAlias"),
                        alias.name,
                        alias_platform_label(locale, &alias.platform)
                    ))
                } else if !hit.name_platforms.is_empty() {
                    Some(
                        hit.name_platforms
                            .iter()
                            .map(|platform| alias_platform_label(locale, platform))
                            .collect::<Vec<_>>()
                            .join(", "),
                    )
                } else {
                    None
                };

                rows = rows.child(
                    gpui_kit::base::Button::new(SharedString::from(format!("player-row-{pid}")))
                        .items_stretch()
                        .tab_stop(false)
                        .aria_selected(selected)
                        .v_flex()
                        .gap(px(2.0))
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(if selected { p.accent } else { p.border })
                        .bg(if selected { p.selected } else { p.surface })
                        .cursor_pointer()
                        .on_click(move |_, window, cx| {
                            ent.update(cx, |ws, cx| {
                                ws.list_focus.focus(window, cx);
                                ws.select_entry(PlayerSelection::Real(pid), cx);
                            });
                        })
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_label()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text)
                                        .child(hit.profile.display_name.clone())
                                        .when_some(
                                            hit.profile
                                                .country_code
                                                .as_deref()
                                                .and_then(country_for_code),
                                            |name, country| {
                                                name.h_flex().gap(px(6.0)).child(
                                                    div().text_meta().text_color(p.muted).child(
                                                        format!(
                                                            "{} {}",
                                                            country.flag(),
                                                            country.alpha3
                                                        ),
                                                    ),
                                                )
                                            },
                                        ),
                                )
                                .when_some(hit.profile.virtual_profile.as_ref(), |this, vp| {
                                    this.child(
                                        div()
                                            .text_micro()
                                            .px(px(5.0))
                                            .py(px(1.0))
                                            .rounded(px(3.0))
                                            .bg(p.surface_alt)
                                            .text_color(p.muted)
                                            .child(vp.name.clone()),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .justify_between()
                                .text_meta()
                                .tabular_nums()
                                .text_color(p.muted)
                                .child(I18n::format(
                                    locale,
                                    "player-directory",
                                    "counts",
                                    &[
                                        ("matches", Param::from(hit.profile.match_count)),
                                        ("games", Param::from(hit.profile.game_count)),
                                    ],
                                )),
                        )
                        .when_some(sub_meta, |this, meta| {
                            this.child(div().text_micro().text_color(p.muted).child(meta))
                        }),
                );
            }
        }

        let page_ent = entity.clone();
        div()
            .v_flex()
            .w(px(320.0))
            .h_full()
            .min_h(px(0.0))
            .border_r_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(
                div()
                    .v_flex()
                    .gap(px(8.0))
                    .p(px(12.0))
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_panel().text_color(p.text).child(I18n::t(
                                locale,
                                "player-directory",
                                "title",
                            )))
                            .child(div().text_meta().tabular_nums().text_color(p.muted).child(
                                I18n::format(
                                    locale,
                                    "player-directory",
                                    "playerCount",
                                    &[("count", Param::from(self.players_total))],
                                ),
                            )),
                    )
                    .child(Input::new(&self.search_input))
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(sort_btn("players-sort-name", PlayerSort::Name, "player"))
                            .child(sort_btn(
                                "players-sort-matches",
                                PlayerSort::Matches,
                                "matches",
                            ))
                            .child(sort_btn("players-sort-games", PlayerSort::Games, "games")),
                    ),
            )
            .child(rows)
            .child(
                div()
                    .v_flex()
                    .items_center()
                    .gap(px(4.0))
                    .p(px(8.0))
                    .border_t_1()
                    .border_color(p.border)
                    .child(rows_per_page(
                        "players-list-page-size",
                        self.players_page_size,
                        p,
                        cx,
                        cx.listener(|ws, &size, _, cx| {
                            ws.players_page_size = size;
                            ws.players_page = 1;
                            save_page_size(DIRECTORY_TABLE_ID, size, cx);
                            ws.load_players(cx);
                            cx.notify();
                        }),
                    ))
                    .when(last_page > 1, |footer| {
                        footer.child(
                            NumberedSearchPagination::new(
                                "players-list-pagination",
                                self.players_page,
                                last_page,
                            )
                            .disabled(self.players_loading)
                            .palette(p)
                            .on_select(move |page, _, cx| {
                                page_ent.update(cx, |ws, cx| {
                                    ws.players_page = page;
                                    ws.load_players(cx);
                                });
                            }),
                        )
                    }),
            )
    }

    fn render_detail_pane(
        &self,
        p: NeonPalette,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let entity = cx.entity().clone();
        let error_banner = self.error_message.clone().map(|msg| {
            StatusBanner::new("players-error-banner", BannerKind::Error, msg).palette(p)
        });
        let Some(details) = &self.details else {
            let msg = if self.details_loading {
                I18n::t(locale, "player-directory", "loading")
            } else {
                I18n::t(locale, "player-directory", "choose")
            };
            return div()
                .flex_1()
                .h_full()
                .p(px(24.0))
                .text_body()
                .text_color(p.muted)
                .when(error_banner.is_none(), |this| this.child(msg))
                .children(error_banner)
                .into_any_element();
        };

        let (
            profile_id,
            title,
            match_count,
            rateable_count,
            game_count,
            ratings,
            is_virtual,
            is_me,
        ) = match details {
            SelectedDetails::Real(d) => (
                d.profile.id,
                d.profile.display_name.clone(),
                d.profile.match_count,
                d.rateable_match_count,
                d.profile.game_count,
                &d.ratings,
                false,
                false,
            ),
            SelectedDetails::Virtual(v) => (
                v.profile.id,
                v.profile.name.clone(),
                v.profile.match_count,
                v.profile.rateable_match_count,
                v.profile.game_count,
                &v.ratings,
                true,
                v.profile.is_me,
            ),
        };

        // Header action buttons
        let header_actions = match details {
            SelectedDetails::Real(d) => {
                let edit_det = d.clone();
                let merge_det = d.clone();
                let ent_edit = entity.clone();
                let ent_merge = entity.clone();
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        ActionButton::new("player-action-edit")
                            .icon(ActionIconName::Edit)
                            .label(I18n::t(locale, "player-directory", "editShort"))
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                open_edit_player_dialog(
                                    edit_det.clone(),
                                    ent_edit.clone(),
                                    window,
                                    cx,
                                );
                            }),
                    )
                    .child(
                        ActionButton::new("player-action-merge")
                            .icon(ActionIconName::Merge)
                            .label(I18n::t(locale, "player-directory", "mergeShort"))
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                open_merge_player_dialog(
                                    merge_det.clone(),
                                    ent_merge.clone(),
                                    window,
                                    cx,
                                );
                            }),
                    )
                    .into_any_element()
            }
            SelectedDetails::Virtual(v) => {
                let add_det = v.clone();
                let ren_det = v.clone();
                let del_det = v.clone();
                let ent_add = entity.clone();
                let ent_ren = entity.clone();
                let ent_del = entity.clone();
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        ActionButton::new("vp-action-add-member")
                            .icon(ActionIconName::Add)
                            .label(I18n::t(locale, "virtual-player", "addMember"))
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                open_add_virtual_member_dialog(
                                    add_det.clone(),
                                    ent_add.clone(),
                                    window,
                                    cx,
                                );
                            }),
                    )
                    .child(
                        ActionButton::new("vp-action-rename")
                            .icon(ActionIconName::Edit)
                            .label(I18n::t(locale, "virtual-player", "rename"))
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                open_rename_virtual_profile_dialog(
                                    &ren_det,
                                    ent_ren.clone(),
                                    window,
                                    cx,
                                );
                            }),
                    )
                    .child(
                        ActionButton::new("vp-action-delete")
                            .icon(ActionIconName::Delete)
                            .label(I18n::t(locale, "virtual-player", "delete"))
                            .danger()
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                open_delete_virtual_profile_dialog(
                                    &del_det,
                                    ent_del.clone(),
                                    window,
                                    cx,
                                );
                            }),
                    )
                    .into_any_element()
            }
        };

        let identity_section = match details {
            SelectedDetails::Real(d) => {
                let title = I18n::t(locale, "player-directory", "aliases");
                let aliases = div()
                    .id("player-profile-aliases")
                    .test_support()
                    .role(gpui_kit::Role::Group)
                    .aria_label(title)
                    .v_flex()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_panel()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(alias_chips(&d.aliases, locale, p));
                let mut section = div().v_flex().gap(px(8.0)).child(aliases);
                if let Some(vp) = &d.profile.virtual_profile {
                    let vp_id = vp.id;
                    let ent = entity.clone();
                    section = section.child(
                        div().h_flex().child(
                            gpui_kit::base::Button::new("player-part-of-vp")
                                .h_flex()
                                .items_center()
                                .gap(px(4.0))
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(p.accent)
                                .bg(p.selected)
                                .cursor_pointer()
                                .text_meta()
                                .text_color(p.accent)
                                .on_click(move |_, _, cx| {
                                    ent.update(cx, |ws, cx| {
                                        ws.select_entry(PlayerSelection::Virtual(vp_id), cx);
                                    });
                                })
                                .child(format!(
                                    "{}: {}",
                                    I18n::t(locale, "virtual-player", "partOf"),
                                    vp.name
                                )),
                        ),
                    );
                }
                section.into_any_element()
            }
            SelectedDetails::Virtual(v) => {
                let vp_id = v.profile.id;
                let vp_ver = v.profile.version;
                let title = I18n::t(locale, "virtual-player", "includedProfiles");
                let mut section = div()
                    .id("virtual-profile-members")
                    .test_support()
                    .role(gpui_kit::Role::Group)
                    .aria_label(title)
                    .v_flex()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_panel()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    );
                if v.members.is_empty() {
                    section = section.child(div().text_meta().text_color(p.muted).child(I18n::t(
                        locale,
                        "virtual-player",
                        "noMembers",
                    )));
                } else {
                    for member in &v.members {
                        let mid = member.id;
                        let ent_open = entity.clone();
                        let ent_rem = entity.clone();
                        section = section.child(
                            div()
                                .id(SharedString::from(format!("vp-member-chip-{mid}")))
                                .test_support()
                                .role(gpui_kit::Role::Group)
                                .aria_label(member.display_name.clone())
                                .v_flex()
                                .gap(px(6.0))
                                .px(px(8.0))
                                .py(px(6.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(p.border)
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .child(
                                            gpui_kit::base::Button::new(SharedString::from(
                                                format!("vp-member-open-{mid}"),
                                            ))
                                            .cursor_pointer()
                                            .text_meta()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.accent)
                                            .on_click(move |_, _, cx| {
                                                ent_open.update(cx, |ws, cx| {
                                                    ws.select_entry(PlayerSelection::Real(mid), cx);
                                                });
                                            })
                                            .child(
                                                format!(
                                                    "{} ({})",
                                                    member.display_name,
                                                    format_int(locale, member.match_count)
                                                ),
                                            ),
                                        )
                                        .child(
                                            ActionButton::new(SharedString::from(format!(
                                                "vp-member-remove-{mid}"
                                            )))
                                            .icon(ActionIconName::Close)
                                            .tooltip(I18n::t(
                                                locale,
                                                "virtual-player",
                                                "removeMember",
                                            ))
                                            .ghost()
                                            .dense_nav()
                                            .disabled(self.removing_member.is_some())
                                            .palette(p)
                                            .on_click(move |_, _, cx| {
                                                ent_rem.update(cx, |ws, cx| {
                                                    ws.remove_virtual_member(
                                                        vp_id, mid, vp_ver, cx,
                                                    );
                                                });
                                            }),
                                        ),
                                )
                                .child(alias_chips(&member.aliases, locale, p)),
                        );
                    }
                }
                section.into_any_element()
            }
        };

        // Count each rated match once across analysis profiles and both sides.
        let unrated_remaining = (rateable_count - self.rated_matches as i64).max(0);
        let analyze_ent = entity.clone();

        let pr_card = |label: SharedString, value: Option<f64>, accent_color: Hsla| {
            div()
                .v_flex()
                .gap(px(2.0))
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface_alt)
                .min_w(px(120.0))
                .child(div().text_meta().text_color(p.muted).child(label))
                .child(
                    div()
                        .text_subject()
                        .tabular_nums()
                        .text_color(if value.is_some() {
                            accent_color
                        } else {
                            p.muted
                        })
                        .child(
                            value
                                .map(|v| format_pr(locale, v))
                                .unwrap_or_else(|| "—".to_string()),
                        ),
                )
        };

        let profile_rows = ratings.iter().map(|rating| {
            div()
                .v_flex()
                .gap(px(4.0))
                .child(
                    div()
                        .text_label()
                        .text_color(p.text)
                        .child(rating.profile.clone()),
                )
                .child(div().text_meta().text_color(p.muted).child(I18n::format(
                    locale,
                    "player-directory",
                    "coverage",
                    &[
                        ("rated", Param::from(rating.match_count)),
                        ("total", Param::from(rateable_count)),
                    ],
                )))
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(pr_card(
                            I18n::t(locale, "player-directory", "prTrendTotal").into(),
                            Some(rating.value),
                            p.accent,
                        ))
                        .child(pr_card(
                            I18n::t(locale, "player-directory", "prTrendChecker").into(),
                            rating.checker_value,
                            p.success_text,
                        ))
                        .child(pr_card(
                            I18n::t(locale, "player-directory", "prTrendCube").into(),
                            rating.cube_value,
                            p.bad_text,
                        )),
                )
        });

        let pr_section = div()
            .v_flex()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .flex_wrap()
                    .child(div().text_panel().text_color(p.text).child(I18n::t(
                        locale,
                        "player-directory",
                        "pr",
                    )))
                    .when(unrated_remaining > 0, |this| {
                        this.child(
                            ActionButton::new("player-analyze-unrated-btn")
                                .icon(ActionIconName::Analysis)
                                .label(I18n::format(
                                    locale,
                                    "player-directory",
                                    "analyzeRest",
                                    &[("count", Param::from(unrated_remaining))],
                                ))
                                .disabled(self.analyzing_unrated)
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    analyze_ent.update(cx, |ws, cx| ws.start_analyze_unrated(cx));
                                }),
                        )
                    }),
            )
            .when(ratings.is_empty(), |section| {
                section
                    .child(div().text_body().text_color(p.muted).child(I18n::t(
                        locale,
                        "player-directory",
                        "noPr",
                    )))
                    .child(div().text_meta().text_color(p.muted).child(I18n::format(
                        locale,
                        "player-directory",
                        "coverage",
                        &[
                            ("rated", Param::from(0_i64)),
                            ("total", Param::from(rateable_count)),
                        ],
                    )))
            })
            .children(profile_rows);

        // The match list is database-filtered and paginated.
        let matches_last_page = (self.matches_total.max(0) as usize)
            .div_ceil(self.matches_page_size)
            .max(1);
        let match_pagination = |id: &'static str| {
            let ent = entity.clone();
            NumberedSearchPagination::new(id, self.matches_page, matches_last_page)
                .disabled(self.matches_loading)
                .palette(p)
                .on_select(move |page, _, cx| {
                    ent.update(cx, |ws, cx| {
                        ws.matches_page = page;
                        ws.load_selected_matches(cx);
                    });
                })
        };
        // Match list with database filter + pagination
        let db_bar = database_scope_choices(
            "player-matches-database",
            &self.databases,
            self.selected_database_id,
            |ws, database, cx| {
                ws.selected_database_id = database;
                ws.matches_page = 1;
                ws.load_selected_matches(cx);
                cx.notify();
            },
            window,
            cx,
        );

        let mut match_section = div()
            .v_flex()
            .gap(px(4.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .flex_wrap()
                    .child(div().text_panel().text_color(p.text).child(I18n::t(
                        locale,
                        "player-directory",
                        "matches",
                    )))
                    .child(db_bar),
            );

        let layout = table::Layout::new(MATCHES_TABLE_ID, cx);
        let columns = layout.columns([
            (Fixed(96.), I18n::t(locale, "player-directory", "date")),
            (Fill(80.), I18n::t(locale, "position-browser", "opponent")),
            (
                Fixed(86.),
                I18n::t(locale, "player-directory", "matchFormat"),
            ),
            (Fixed(80.), I18n::t(locale, "library", "result")),
            (Fixed(64.), I18n::t(locale, "player-directory", "prColumn")),
            (Fixed(90.), I18n::t(locale, "library", "actions")),
        ]);
        let cell = table::cells(&columns);
        let mut match_table =
            table::sized(
                "player-matches-table",
                p,
                columns.map(|(width, _)| width),
                6.,
            )
            .accessibility_label(I18n::t(locale, "player-directory", "matches"))
            .column_count(columns.len())
            .row_count(self.matches.len() + 1)
            .child(table::header("player-matches-header", p).children(
                columns.iter().enumerate().map(|(index, (width, label))| {
                    width.apply(if index < 5 {
                        let order = layout.sort().unwrap_or((0, true));
                        let descending = (order.0 == index).then_some(order.1);
                        let owner = entity.clone();
                        let head = table::head(index + 1).child(table::sort_button(
                            index,
                            label,
                            descending,
                            p,
                            move |_, cx| {
                                table::update_preferences("player-matches-table", cx, |prefs| {
                                    prefs.sort = Some(crate::local_state::TableSort::new(
                                        index.to_string(),
                                        descending == Some(false),
                                    ));
                                });
                                owner.update(cx, |workspace, cx| {
                                    workspace.matches_page = 1;
                                    workspace.load_selected_matches(cx);
                                });
                            },
                        ));
                        layout.resize_head(head, index, p)
                    } else {
                        layout.head_end(index, label, p)
                    })
                }),
            ));

        if self.matches_loading && self.matches.is_empty() {
            match_section = match_section
                .child(table::scroll("player-matches-scroll", match_table))
                .child(
                    div()
                        .p(px(12.0))
                        .text_body()
                        .text_color(p.muted)
                        .child(I18n::t(locale, "player-directory", "loading")),
                );
        } else if self.matches.is_empty() {
            match_section = match_section
                .child(table::scroll("player-matches-scroll", match_table))
                .child(
                    div()
                        .p(px(12.0))
                        .text_body()
                        .text_color(p.muted)
                        .child(I18n::t(locale, "player-directory", "noMatches")),
                );
        } else {
            for (idx, m) in self.matches.iter().enumerate() {
                let view = resolve_match_perspective(m);
                let mid = m.id;
                let ent_open = entity.clone();
                let ent_opp = entity.clone();
                let opp_id = view.opponent_id;
                let opp_name = view.opponent_name.clone();

                let date_text = m
                    .played_on
                    .map(|d| crate::i18n::format_match_date_medium(locale, d))
                    .unwrap_or_else(|| "—".to_string());
                let format_text = I18n::match_length(locale, m.match_length);
                let score_text = match (view.player_score, view.opponent_score) {
                    (Some(ps), Some(os)) => format!("{ps}–{os}"),
                    _ => "—".to_string(),
                };
                let score_color = match view.outcome {
                    PlayerMatchOutcome::Win => p.success_text,
                    PlayerMatchOutcome::Loss => p.danger_text,
                    _ => p.text,
                };
                let opp_cell = if !view.both_sides {
                    gpui_kit::base::Button::new(SharedString::from(format!("match-opp-{mid}")))
                        .justify_start()
                        .w_full()
                        .cursor_pointer()
                        .text_color(p.accent)
                        .font_weight(FontWeight::MEDIUM)
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            let name = opp_name.clone();
                            ent_opp.update(cx, |ws, cx| {
                                ws.select_opponent(opp_id, name, window, cx);
                            });
                        })
                        .child(view.opponent_name)
                        .into_any_element()
                } else {
                    div()
                        .w_full()
                        .text_color(p.muted)
                        .child(I18n::t(locale, "player-directory", "bothSides"))
                        .into_any_element()
                };

                match_table = match_table.child(
                    table::row(
                        SharedString::from(format!("player-match-row-{mid}")),
                        idx + 2,
                        p,
                    )
                    .child(cell(1).text_color(p.muted).child(date_text))
                    .child(cell(2).child(opp_cell))
                    .child(cell(3).text_color(p.text).child(format_text))
                    .child(
                        cell(4)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(score_color)
                            .child(score_text),
                    )
                    .child(
                        cell(5).text_color(p.text).child(
                            view.player_pr
                                .map(|v| format_pr(locale, v))
                                .unwrap_or_else(|| "—".to_string()),
                        ),
                    )
                    .child(
                        cell(6).h_flex().justify_end().child(
                            ActionButton::new(SharedString::from(format!(
                                "player-open-match-{mid}"
                            )))
                            .icon(ActionIconName::Analysis)
                            .label(I18n::t(locale, "player-directory", "openMatch"))
                            .ghost()
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent_open.update(cx, |_, cx| {
                                    cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                                        match_id: mid,
                                        game_no: None,
                                        position_id: None,
                                        decision_no: None,
                                    });
                                });
                            }),
                        ),
                    ),
                );
            }
            match_section =
                match_section.child(table::scroll("player-matches-scroll", match_table));
        }

        match_section = match_section.child(
            div()
                .h_flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .pt(px(8.0))
                .child(rows_per_page(
                    "player-matches-page-size",
                    self.matches_page_size,
                    p,
                    cx,
                    cx.listener(|ws, &size, _, cx| {
                        ws.matches_page_size = size;
                        ws.matches_page = 1;
                        save_page_size(MATCHES_TABLE_ID, size, cx);
                        ws.load_selected_matches(cx);
                        cx.notify();
                    }),
                ))
                .when(matches_last_page > 1, |footer| {
                    footer.child(match_pagination("player-matches-pagination"))
                }),
        );

        let tab_items: Vec<TextNavItem> = DetailTab::ALL
            .iter()
            .map(|tab| {
                TextNavItem::new(tab.id(), tab.label(locale))
                    .element_id(format!("player-detail-tab-{}", tab.id()))
            })
            .collect();
        let tab_ent = entity.clone();
        let tab_bar = div()
            .id("player-detail-tabs-container")
            .test_support()
            .key_context(CTX_TEXT_NAV)
            .on_action(cx.listener(|ws, _: &NavPrev, _, cx| {
                ws.step_detail_tab(RovingStep::Prev, cx);
            }))
            .on_action(cx.listener(|ws, _: &NavNext, _, cx| {
                ws.step_detail_tab(RovingStep::Next, cx);
            }))
            .on_action(cx.listener(|ws, _: &NavFirst, _, cx| {
                ws.step_detail_tab(RovingStep::First, cx);
            }))
            .on_action(cx.listener(|ws, _: &NavLast, _, cx| {
                ws.step_detail_tab(RovingStep::Last, cx);
            }))
            .border_b_1()
            .border_color(p.border)
            .child(
                TextNavBar::new("player-detail-tabs", tab_items)
                    .active(Some(self.detail_tab.id()))
                    .density(TextNavDensity::Inline)
                    .palette(p)
                    .on_select(move |id, _, cx| {
                        if let Some(tab) = DetailTab::ALL.into_iter().find(|tab| tab.id() == id) {
                            tab_ent.update(cx, |ws, cx| ws.set_detail_tab(tab, cx));
                        }
                    }),
            );

        let reload_ent = entity;

        div()
            .id("players-detail-pane")
            .test_support()
            .track_scroll(&self.detail_scroll)
            .v_flex()
            .flex_1()
            .h_full()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .gap(px(14.0))
            .p(px(20.0))
            .when_some(self.status_notice.clone(), |this, msg| {
                this.child(
                    StatusBanner::new("players-status-notice", BannerKind::Success, msg).palette(p),
                )
            })
            .when_some(self.conflict_message.clone(), |this, msg| {
                this.child(
                    StatusBanner::new("players-conflict-banner", BannerKind::Warning, msg)
                        .palette(p)
                        .on_retry(
                            I18n::t(locale, "player-directory", "reload"),
                            move |_, _, cx| {
                                reload_ent.update(cx, |ws, cx| {
                                    ws.conflict_message = None;
                                    ws.load_selected_details(cx);
                                    ws.load_virtuals_and_databases(cx);
                                });
                            },
                        ),
                )
            })
            .children(error_banner)
            // Header card
            .child(
                div()
                    .v_flex()
                    .gap(px(10.0))
                    .p(px(16.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .child(
                        div()
                            .h_flex()
                            .items_start()
                            .justify_between()
                            .gap(px(12.0))
                            .flex_wrap()
                            .child(
                                div()
                                    .v_flex()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "player-profile-title-{profile_id}"
                                                    )))
                                                    .test_support()
                                                    .text_page()
                                                    .text_color(p.text)
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .text_meta()
                                                    .px(px(6.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(p.surface_alt)
                                                    .text_color(p.muted)
                                                    .child(if is_virtual {
                                                        I18n::t(locale, "virtual-player", "kind")
                                                    } else {
                                                        I18n::t(
                                                            locale,
                                                            "player-directory",
                                                            "profile",
                                                        )
                                                    }),
                                            )
                                            .when(is_me, |this| {
                                                this.child(
                                                    div()
                                                        .text_meta()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .px(px(6.0))
                                                        .py(px(2.0))
                                                        .rounded(px(4.0))
                                                        .bg(p.accent)
                                                        .text_color(p.accent_text)
                                                        .child(I18n::t(
                                                            locale,
                                                            "virtual-player",
                                                            "me",
                                                        )),
                                                )
                                            }),
                                    )
                                    .child(
                                        div().text_meta().tabular_nums().text_color(p.muted).child(
                                            I18n::format(
                                                locale,
                                                "player-directory",
                                                "counts",
                                                &[
                                                    ("matches", Param::from(match_count)),
                                                    ("games", Param::from(game_count)),
                                                ],
                                            ),
                                        ),
                                    ),
                            )
                            .child(header_actions),
                    )
                    .when_some(
                        match details {
                            SelectedDetails::Real(details) => {
                                render_profile_metadata(details, locale, p)
                            }
                            SelectedDetails::Virtual(_) => None,
                        },
                        |card, metadata| card.child(metadata),
                    )
                    .child(identity_section),
            )
            .child(tab_bar)
            .map(|this| match self.detail_tab {
                DetailTab::Profile => this.child(pr_section).child(match_section),
                DetailTab::Stats => {
                    this.children(self.stats_view.as_ref().map(|(view, _)| view.clone()))
                }
                DetailTab::Insights => {
                    this.children(self.insights_view.as_ref().map(|(view, _)| view.clone()))
                }
            })
            .into_any_element()
    }
}

fn render_profile_metadata(
    details: &PlayerDetails,
    locale: Locale,
    palette: NeonPalette,
) -> Option<gpui_kit::Div> {
    let country = details
        .profile
        .country_code
        .as_deref()
        .and_then(country_for_code);
    let year = details.birth_year;
    let pr = details.profile_pr;
    if country.is_none()
        && year.is_none()
        && pr.is_none()
        && details.comment.trim().is_empty()
        && details.tags.is_empty()
    {
        return None;
    }

    let label = |key| I18n::t(locale, "player-directory", key);
    let fact = |key, value: String| {
        div()
            .h_flex()
            .gap(px(4.0))
            .items_baseline()
            .child(
                div()
                    .text_meta()
                    .text_color(palette.muted)
                    .child(label(key)),
            )
            .child(div().text_label().text_color(palette.text).child(value))
    };
    Some(
        div()
            .v_flex()
            .gap(px(8.0))
            .when(
                country.is_some() || year.is_some() || pr.is_some(),
                |block| {
                    block.child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .gap(px(14.0))
                            .when_some(country, |row, country| {
                                row.child(fact(
                                    "country",
                                    format!(
                                        "{} {} ({})",
                                        country.flag(),
                                        country_name(locale, country),
                                        country.alpha3
                                    ),
                                ))
                            })
                            .when_some(year, |row, year| {
                                row.child(fact("birthYear", year.to_string()))
                            })
                            .when_some(pr, |row, pr| {
                                row.child(fact("profilePr", format_decimal(locale, pr, 0, 3)))
                            }),
                    )
                },
            )
            .when(!details.comment.trim().is_empty(), |block| {
                block.child(
                    div()
                        .v_flex()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_meta()
                                .text_color(palette.muted)
                                .child(label("comment")),
                        )
                        .child(
                            div()
                                .text_body()
                                .text_color(palette.text)
                                .whitespace_normal()
                                .child(details.comment.clone()),
                        ),
                )
            })
            .when(!details.tags.is_empty(), |block| {
                block.child(
                    div()
                        .h_flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_meta()
                                .text_color(palette.muted)
                                .child(label("tags")),
                        )
                        .children(details.tags.iter().map(|tag| tag_badge(tag, None, palette))),
                )
            }),
    )
}

impl EventEmitter<WorkspaceEvent> for PlayersWorkspace {}

impl Focusable for PlayersWorkspace {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PlayersWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);

        div()
            .id("players-workspace")
            .test_support()
            .track_focus(&self.focus_handle)
            .v_flex()
            .size_full()
            .min_h(px(0.0))
            .bg(p.bg)
            .text_color(p.text)
            .child(self.render_virtual_strip(p, locale, cx))
            .child(
                div()
                    .h_flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(self.render_master_list(p, locale, cx))
                    .child(self.render_detail_pane(p, locale, window, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configure_app;
    use crate::local_state::LocalUiState;
    use chrono::NaiveDate;
    use gpui_kit::{
        WindowOptions,
        component::WindowExt,
        test::{TestQueryExt, TestWindowExt},
    };
    use neondojo::player_directory::{PlayerAlias, PlayerProfile, PlayerRating, PlayerRatingPoint};
    use std::sync::{Arc, Mutex};

    #[gpui_kit::test]
    fn player_tables_remember_separate_page_sizes(cx: &mut gpui_kit::TestAppContext) {
        let (window, workspace) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| PlayersWorkspace::new(window, cx))
            })
            .unwrap()
        });
        let (directory, matches) = ("players-list-page-size", "player-matches-page-size");
        workspace.update(cx, |ws, cx| {
            let id = Uuid::new_v4();
            ws.selection = Some(PlayerSelection::Real(id));
            ws.details = Some(SelectedDetails::Real(PlayerDetails {
                profile: PlayerProfile {
                    id,
                    display_name: "Alice".into(),
                    first_name: "Alice".into(),
                    last_name: String::new(),
                    match_count: 0,
                    game_count: 0,
                    version: 1,
                    country_code: None,
                    virtual_profile: None,
                },
                birth_year: None,
                profile_pr: None,
                comment: String::new(),
                tags: Vec::new(),
                aliases: Vec::new(),
                ratings: Vec::new(),
                rating_history: Vec::new(),
                rateable_match_count: 0,
            }));
            ws.players_total = 151;
            ws.players_page = 3;
            cx.notify();
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.within(directory).find_by_label("50").checked(),
                Some(true)
            );
            assert_eq!(
                window.within(matches).find_by_label("50").checked(),
                Some(true)
            );
            window.within(directory).click(1usize, cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(directory).find_by_label("75").checked(),
                Some(true)
            );
            assert_eq!(
                window.within(matches).find_by_label("50").checked(),
                Some(true)
            );
            assert_eq!(workspace.read(cx).players_page, 1);
            window.within(matches).click(2usize, cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(matches).find_by_label("100").checked(),
                Some(true)
            );
            assert_eq!(saved_page_size(DIRECTORY_TABLE_ID, cx), 75);
            assert_eq!(saved_page_size(MATCHES_TABLE_ID, cx), 100);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn players_workspace_renders_and_emits_analysis_events(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let opened = Arc::new(Mutex::new(None::<Uuid>));
        let bulk = Arc::new(Mutex::new(Vec::<Uuid>::new()));
        let opened_slot = Arc::clone(&opened);
        let bulk_slot = Arc::clone(&bulk);

        let (window, workspace) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                    let ws = cx.new(|cx| PlayersWorkspace::new(window, cx));
                    cx.subscribe(&ws, move |_, event: &WorkspaceEvent, _| match event {
                        WorkspaceEvent::OpenMatchInAnalysis { match_id, .. } => {
                            *opened_slot.lock().unwrap() = Some(*match_id);
                        }
                        WorkspaceEvent::StartBulkAnalysis { match_ids } => {
                            *bulk_slot.lock().unwrap() = match_ids.clone();
                        }
                        _ => {}
                    })
                    .detach();
                    ws
                })
            })
            .expect("open players window");

        // Populate synthetic real player details + rating trend and draw full detail layout.
        let pid = Uuid::new_v4();
        let sample_details = PlayerDetails {
            profile: PlayerProfile {
                id: pid,
                display_name: "Hendrik".into(),
                first_name: "Hendrik".into(),
                last_name: "Reh".into(),
                version: 1,
                match_count: 12,
                game_count: 64,
                country_code: Some("DEU".into()),
                virtual_profile: None,
            },
            birth_year: Some(1985),
            profile_pr: Some(4.2),
            comment: "Club player".into(),
            tags: vec!["tournament".into()],
            rateable_match_count: 12,
            aliases: vec![
                PlayerAlias {
                    platform: "neondojo".into(),
                    name: "Hendrik".into(),
                },
                PlayerAlias {
                    platform: "opengammon.com".into(),
                    name: "rivera24".into(),
                },
                PlayerAlias {
                    platform: "backgammongalaxy.com".into(),
                    name: "rivera24".into(),
                },
            ],
            ratings: vec![PlayerRating {
                profile: "gnubg-2ply".into(),
                value: 4.25,
                checker_value: Some(3.7),
                cube_value: Some(5.5),
                match_count: 3,
            }],
            rating_history: vec![
                PlayerRatingPoint {
                    match_id: Uuid::new_v4(),
                    date: NaiveDate::from_ymd_opt(2026, 2, 1).unwrap().into(),
                    profile: "gnubg-2ply".into(),
                    value: 5.0,
                    decisions: 100,
                    checker_value: Some(4.4),
                    cube_value: Some(6.2),
                },
                PlayerRatingPoint {
                    match_id: Uuid::new_v4(),
                    date: NaiveDate::from_ymd_opt(2026, 2, 10).unwrap().into(),
                    profile: "gnubg-2ply".into(),
                    value: 3.5,
                    decisions: 100,
                    checker_value: Some(3.0),
                    cube_value: Some(4.8),
                },
            ],
        };

        let m1 = Uuid::new_v4();
        let m2 = Uuid::new_v4();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("players-workspace").visible());
            assert!(window.find("virtual-player-strip").visible());

            workspace.update(cx, |ws, cx| {
                ws.databases = vec![crate::workspaces::scope_picker::test_database("League")];
                ws.on_player_updated(sample_details, cx);
                assert_eq!(ws.current_selection(), Some(PlayerSelection::Real(pid)));
                assert!(ws.stats_view.is_none());
            });
            window.render_frame(cx);
            assert_eq!(
                window.find("player-profile-aliases").label(),
                Some("Aliases")
            );
            for alias in [
                "Hendrik · NeonDojo",
                "rivera24 · opengammon.com",
                "rivera24 · backgammongalaxy.com",
            ] {
                assert!(
                    window
                        .within("player-profile-aliases")
                        .find_by_label(alias)
                        .visible()
                );
            }
            // The PR charts moved to the Stats tab, which opens from the tab bar.
            assert!(window.find("player-detail-tab-profile").visible());
            window.click("player-detail-tab-stats", cx);
            window.render_frame(cx);
            assert_eq!(workspace.read(cx).detail_tab, DetailTab::Stats);
            assert!(window.find("player-stats-trend").visible());
            window.click("player-detail-tab-insights", cx);
            window.render_frame(cx);
            assert!(window.find("player-insights").visible());
            assert!(workspace.read(cx).stats_view.is_some());
            window.click("player-detail-tab-profile", cx);
            window.render_frame(cx);

            workspace.update(cx, |ws, cx| {
                ws.matches_page = 2;
                cx.notify();
            });
            let scope = "player-matches-database";
            window.within(scope).click(1usize, cx);
            let ws = workspace.read(cx);
            assert_eq!(ws.selected_database_id, Some(ws.databases[0].id));
            assert_eq!(ws.matches_page, 1);
            window.within(scope).click(0usize, cx);
            assert_eq!(workspace.read(cx).selected_database_id, None);

            window.click("player-action-edit", cx);
            window.render_frame(cx);
            assert_eq!(
                window.find_by_label("Country").value(),
                Some("🇩🇪 Germany (DEU)")
            );
            assert_eq!(window.find_by_label("Year of birth").value(), Some("1985"));
            assert_eq!(window.find_by_label("Profile PR").value(), Some("4.2"));
            assert_eq!(window.find_by_label("Comment").value(), Some("Club player"));
            assert_eq!(window.find_by_label("Tags").value(), Some("tournament"));
            let platforms = "player-alias-platform";
            assert_eq!(
                window
                    .within(platforms)
                    .find_by_label("Other sources")
                    .checked(),
                Some(true)
            );
            let labels = [
                "Other sources",
                "backgammongalaxy.com",
                "opengammon.com",
                "NeonDojo",
            ];
            for (index, label) in labels.iter().enumerate().skip(1) {
                window.within(platforms).click(index, cx);
                window.render_frame(cx);
                assert_eq!(
                    window.within(platforms).find_by_label(label).checked(),
                    Some(true)
                );
                assert_eq!(
                    window
                        .within(platforms)
                        .find_by_label(labels[index - 1])
                        .checked(),
                    Some(false)
                );
            }
            window.click("player-edit-close", cx);
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
            window.click("player-action-edit", cx);
            window.render_frame(cx);
            assert_eq!(
                window
                    .within(platforms)
                    .find_by_label("Other sources")
                    .checked(),
                Some(true)
            );
            window.click("player-edit-country", cx);
        })
        .expect("open country selector");

        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find_by_label("Country").expanded(), Some(true));
            window.input("AUT", cx);
        })
        .expect("search countries by code");

        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.press("enter", cx))
            .expect("choose the country result");

        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find_by_label("Country").value(),
                Some("🇦🇹 Austria (AUT)")
            );
            window.click("player-edit-close", cx);
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            window.click("player-edit-discard", cx);

            workspace.update(cx, |_, cx| {
                cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                    match_id: m1,
                    game_no: None,
                    position_id: None,
                    decision_no: None,
                });
                cx.emit(WorkspaceEvent::StartBulkAnalysis {
                    match_ids: vec![m1, m2],
                });
            });
        })
        .expect("update players window");

        cx.run_until_parked();

        assert_eq!(*opened.lock().unwrap(), Some(m1));
        assert_eq!(*bulk.lock().unwrap(), vec![m1, m2]);
    }

    #[gpui_kit::test]
    async fn an_opponent_in_the_match_list_opens_their_real_profile(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use chrono::Utc;
        use neondojo::player_directory::VirtualPlayerMember;

        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let (window, workspace) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| PlayersWorkspace::new(window, cx))
                })
            })
            .expect("open players window");

        let vp_id = Uuid::new_v4();
        let member_id = Uuid::new_v4();

        let vp_details = VirtualPlayerDetails {
            profile: VirtualPlayerProfile {
                id: vp_id,
                name: "Hendrik (All)".into(),
                is_me: true,
                version: 2,
                member_count: 1,
                match_count: 13,
                rateable_match_count: 13,
                game_count: 65,
            },
            members: vec![VirtualPlayerMember {
                id: member_id,
                display_name: "Hendrik".into(),
                aliases: vec![PlayerAlias {
                    platform: "neondojo".into(),
                    name: "Hendrik".into(),
                }],
                match_count: 13,
            }],
            ratings: Vec::new(),
            rating_history: Vec::new(),
        };

        let matches = (1..=13)
            .rev()
            .map(|index| DatabaseMatch {
                occurrence: None,
                player_sides: Some(vec![0]),
                opponent_player_id: Some(Uuid::from_u128(index)),
                id: Uuid::new_v4(),
                source_available: true,
                play_session_id: None,
                play_paused: false,
                study_report_id: None,
                play_phase: None,
                play_mode: None,
                play_assisted: false,
                match_no: 7,
                filename: "club.xg".into(),
                format: "xg".into(),
                white: "Hendrik".into(),
                black: format!("Opponent {index:02}"),
                match_length: 7,
                position_count: 88,
                created_at: Utc::now(),
                database_id: Uuid::new_v4(),
                display_name: "club".into(),
                played_on: NaiveDate::from_ymd_opt(2026, 3, 15).map(Into::into),
                tournament: None,
                round: None,
                place: None,
                result_state: "white_won".into(),
                white_score: Some(7),
                black_score: Some(4),
                white_pr: Some(3.9),
                black_pr: Some(5.4),
                white_pr_override: None,
                black_pr_override: None,
                pr_method: None,
                pr_profile: None,
                analysis_status: Some("completed".into()),
                game_count: 5,
                import_warning_count: 0,
                tags: Vec::new(),
                comment: String::new(),
                annotation_version: 0,
                version: 1,
            })
            .collect::<Vec<_>>();
        let opp_id = Uuid::from_u128(13);
        let opp_match = matches
            .iter()
            .find(|row| row.opponent_player_id == Some(opp_id))
            .map(|row| row.id)
            .unwrap();

        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.virtuals = vec![vp_details.profile.clone()];
                ws.on_virtual_profile_saved(vp_details, cx);
                ws.matches_total = matches.len() as i64;
                ws.matches = matches;
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(
                workspace.read(cx).current_selection(),
                Some(PlayerSelection::Virtual(vp_id))
            );
            assert_eq!(
                window.find("virtual-profile-members").label(),
                Some("Included player profiles")
            );
            assert!(
                window
                    .within(SharedString::from(format!("vp-member-chip-{member_id}")))
                    .find_by_label("Hendrik · NeonDojo")
                    .visible()
            );
            assert!(
                window
                    .find(SharedString::from(format!("virtual-profile-pill-{vp_id}")))
                    .visible()
            );

            let row = SharedString::from(format!("match-opp-{opp_match}"));
            for _ in 0..20 {
                let viewport = window.find("players-detail-pane").bounds();
                if window.try_find(row.clone()).is_some_and(|target| {
                    target.visible() && viewport.contains(&target.bounds().center())
                }) {
                    break;
                }
                window.scroll(
                    "players-detail-pane",
                    gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-150.))),
                    cx,
                );
            }
            window.click(row, cx);
            window.render_frame(cx);
            assert_eq!(
                workspace.read(cx).current_selection(),
                Some(PlayerSelection::Real(opp_id))
            );
            assert_eq!(workspace.read(cx).detail_scroll.offset().y, px(0.));
        })
        .expect("update players window for opponent switch");
    }
}
