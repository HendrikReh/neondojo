//! Players workspace: Master-detail Player Directory & Virtual Profiles.
//!
//! Features:
//! - Conditional `VirtualPlayerStrip` at top (hidden when no virtual profiles exist;
//!   compact `+ Virtual` action in the sidebar header)
//! - Resizable, dense desktop sidebar (`220–380px`, default `260px`, persisted) with
//!   flat hairline rows, keyboard navigation, and numbered pagination
//! - Sticky 2-row detail header pinned above scrolling content:
//!   - Row 1: Back / Forward history, title, type / `My profile` badges, counts, and actions
//!     (`Refresh`, `Edit`, `Merge…`, `Set as my profile`, `Add to virtual profile…`)
//!   - Row 2: `TextNavBar` (`Profile | Stats | Insights`)
//! - Shared detail sub-tabs:
//!   - Profile: compact Identity/Metadata card (aliases / members / country / tags),
//!     Overall / Checker / Cube PR breakdown (neutral series colors) + in-place bulk analysis,
//!     and double-click / Enter-activatable Match List
//!   - Stats (`stats::PlayerStatsView`): record, PR trend, match lengths, rivals, dice & luck
//!   - Insights (`insights::PlayerInsightsView`): full-directory comparison, hero radar +
//!     8-category ranking, themes, coach's notes, score situations, cube quadrant + stages,
//!     and sticky right-hand error inspector.

mod comparison;
pub mod dialogs;
mod directory;
mod export;
mod insight_charts;
mod insight_common;
mod insights;
pub mod rating_trend;
mod stats;
pub mod summary;

use super::scope_picker::database_scope_choices;
use crate::events::{PlayersTab, WorkspaceEvent};
use crate::i18n::{
    current_locale, format_domain_error, format_facade_task_result, format_task_interruption,
    localized_input,
};
use crate::keybindings::{
    CTX_PLAYERS, CTX_TEXT_NAV, NavFirst, NavLast, NavNext, NavPrev, PlayersNavigateBack,
    PlayersNavigateForward, PlayersRefresh, PlayersTabInsights, PlayersTabProfile, PlayersTabStats,
    SplitterGrow, SplitterGrowFast, SplitterMax, SplitterMin, SplitterReset, SplitterShrink,
    SplitterShrinkFast,
};
use crate::local_state::LocalUiState;
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
pub(crate) use crate::tokio_bridge::{spawn_facade_read, spawn_facade_write};
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::pagination::{
    NumberedSearchPagination, rows_per_page, save_page_size, saved_page_size,
};
use crate::ui::player_aliases::{alias_chips, alias_platform_label};
use crate::ui::splitter::vertical_splitter;
use crate::ui::table::{
    self,
    ColumnWidth::{Fill, Fixed},
};
use crate::ui::tags::tag_badge;
use crate::ui::text_nav::{RovingStep, TextNavBar, TextNavDensity, TextNavItem, next_roving_index};
use comparison::{ComparisonFilter, profile_pr};
use dialogs::{
    is_revision_conflict, open_add_to_virtual_profile_dialog, open_add_virtual_member_dialog,
    open_bulk_analysis_dialog, open_create_virtual_profile_dialog,
    open_delete_virtual_profile_dialog, open_edit_player_dialog, open_merge_player_dialog,
    open_rename_virtual_profile_dialog,
};
use gpui_kit::{
    App, AppContext, BorrowAppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt, Window,
    base::StyledExt,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::FluentBuilder,
    px,
};
use insight_common::{
    PlayerDetailEvent, PlayersPrefUpdate, StatsFilter, checker_series_color, cube_series_color,
    insight_player,
};
use insights::{CompareChoice, PlayerInsightsView};
use neondojo::databases::{Database, DatabaseMatch, LibraryQuery};
use neondojo::player_directory::{
    Country, PlayerDetails, PlayerQuery, PlayerRating, PlayerSearchHit, PlayerSort,
    PlayerSortDirection, RatingComparison, VirtualPlayerDetails, VirtualPlayerProfile, XgReference,
    country_for_code,
};
use neondojo::player_insights::luck::LuckProgress;
use neondojo_i18n::{I18n, Locale, Param, format_decimal, format_int};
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

// The actions column keeps its original preference key when details precede it.
fn match_column_key(index: usize, count: usize) -> usize {
    if index == count - 1 {
        5
    } else if index >= 5 {
        index + 1
    } else {
        index
    }
}

const MIN_SIDEBAR_WIDTH: f32 = 220.0;
const MAX_SIDEBAR_WIDTH: f32 = 380.0;
const DEFAULT_SIDEBAR_WIDTH: f32 = 260.0;
const SIDEBAR_SPLITTER_WIDTH: f32 = 8.0;
const LUCK_BATCH: usize = 10;

fn clamp_sidebar_width(width: f32) -> f32 {
    if !width.is_finite() {
        return DEFAULT_SIDEBAR_WIDTH;
    }
    width.clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH)
}

#[derive(Clone)]
enum SelectedDetails {
    Real(PlayerDetails),
    Virtual(VirtualPlayerDetails),
}

impl SelectedDetails {
    fn ratings(&self) -> &[PlayerRating] {
        match self {
            Self::Real(details) => &details.ratings,
            Self::Virtual(details) => &details.ratings,
        }
    }

    fn rating_history(&self) -> &[neondojo::player_directory::PlayerRatingPoint] {
        match self {
            Self::Real(details) => &details.rating_history,
            Self::Virtual(details) => &details.rating_history,
        }
    }

    fn display_name(&self) -> &str {
        match self {
            Self::Real(details) => &details.profile.display_name,
            Self::Virtual(details) => &details.profile.name,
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

    fn from_pref_str(value: &str) -> Self {
        match value {
            "stats" => Self::Stats,
            "insights" => Self::Insights,
            _ => Self::Profile,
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
    dirty: bool,
    focus_handle: FocusHandle,
    // Sidebar resize state
    sidebar_width: f32,
    stats_stale: bool,
    insights_stale: bool,
    splitter_focus: FocusHandle,
    dragging_splitter: bool,
    drag_start_x: f32,
    drag_start_width: f32,
    drag_saved_width: f32,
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
    list_scroll: ScrollHandle,
    // Back / Forward navigation history
    history: Vec<directory::Visit>,
    restore_focus: Option<neondojo::player_insights::InsightFocus>,
    restore_offset: Option<gpui_kit::Point<gpui_kit::Pixels>>,
    directory: crate::local_state::DirectoryPrefs,
    entries: std::collections::HashMap<Uuid, neondojo::player_directory::DirectoryEntry>,
    open_first: bool,
    matches_dirty: bool,
    exporting: bool,
    _report_observer: Option<Subscription>,
    search_delay: Option<Task<()>>,
    shortcuts_task: Option<Task<()>>,
    _selection_task: Option<Task<()>>,
    history_index: Option<usize>,
    // Selected detail state
    selection: Option<PlayerSelection>,
    details: Option<SelectedDetails>,
    details_loading: bool,
    rated_matches: usize,
    comparison: ComparisonFilter,
    shared_ratings: RatingComparison,
    comparison_task: Option<Task<()>>,
    xg_reference: XgReference,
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
    // In-place actions & banners
    analyzing_unrated: bool,
    profile_targets: Option<Vec<Uuid>>,
    pending_bulk_analysis: Option<Vec<Uuid>>,
    setting_my_profile: bool,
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
    _set_my_profile_task: Option<Task<()>>,
    _luck_task: Option<Task<()>>,
}

impl PlayersWorkspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<crate::app_context::RatingPreference>(Self::mark_dirty_or_refresh)
            .detach();
        let search_input = localized_input("player-directory", "searchHint", window, cx);

        let sub = cx.subscribe(&search_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.search_changed(cx);
            }
        });

        let (detail_tab, insight_filter, sidebar_width) = cx.try_global::<LocalUiState>().map_or(
            (
                DetailTab::Profile,
                StatsFilter::default(),
                DEFAULT_SIDEBAR_WIDTH,
            ),
            |state| {
                (
                    DetailTab::from_pref_str(&state.players.detail_tab),
                    StatsFilter::from_prefs(&state.players),
                    state
                        .players
                        .sidebar_width
                        .map_or(DEFAULT_SIDEBAR_WIDTH, clamp_sidebar_width),
                )
            },
        );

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
            dirty: false,
            focus_handle: cx.focus_handle(),
            sidebar_width,
            stats_stale: false,
            insights_stale: false,
            splitter_focus: cx.focus_handle(),
            dragging_splitter: false,
            drag_start_x: 0.0,
            drag_start_width: sidebar_width,
            drag_saved_width: sidebar_width,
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
            list_scroll: ScrollHandle::new(),
            history: Vec::new(),
            restore_focus: None,
            restore_offset: None,
            directory: cx
                .try_global::<LocalUiState>()
                .map(|s| s.player_directory.clone())
                .unwrap_or_default(),
            entries: Default::default(),
            open_first: false,
            matches_dirty: false,
            exporting: false,
            _report_observer: None,
            search_delay: None,
            shortcuts_task: None,
            _selection_task: None,
            history_index: None,
            selection: None,
            details: None,
            details_loading: false,
            rated_matches: 0,
            comparison: ComparisonFilter::default(),
            shared_ratings: RatingComparison::default(),
            comparison_task: None,
            xg_reference: XgReference::default(),
            detail_scroll: ScrollHandle::new(),
            detail_tab,
            insight_filter,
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
            profile_targets: None,
            pending_bulk_analysis: None,
            setting_my_profile: false,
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
            _set_my_profile_task: None,
            _luck_task: None,
        };
        ws.reload_directory(cx);
        ws
    }

    fn persist_players_prefs(&self, cx: &mut Context<Self>) {
        if !cx.has_global::<LocalUiState>() {
            return;
        }
        let tab = self.detail_tab.id().to_owned();
        let width = clamp_sidebar_width(self.sidebar_width);
        let filter = self.insight_filter;
        cx.update_global::<LocalUiState, _>(|state, _| {
            state.players.detail_tab = tab;
            state.players.sidebar_width = Some(width);
            filter.write_to_prefs(&mut state.players);
            #[cfg(not(test))]
            state.save_debounced(LocalUiState::default_path());
        });
    }

    fn set_sidebar_width(&mut self, width: f32, persist: bool, cx: &mut Context<Self>) {
        let clamped = clamp_sidebar_width(width);
        if (self.sidebar_width - clamped).abs() >= 0.5 {
            self.sidebar_width = clamped;
            if let Some((view, _)) = &self.insights_view {
                view.update(cx, |v, cx| v.set_sidebar_width(clamped, cx));
            }
            if persist {
                self.persist_players_prefs(cx);
            }
            cx.notify();
        } else if persist {
            self.persist_players_prefs(cx);
        }
    }

    fn on_splitter_shrink(&mut self, _: &SplitterShrink, _: &mut Window, cx: &mut Context<Self>) {
        self.set_sidebar_width(self.sidebar_width - 16.0, true, cx);
    }

    fn on_splitter_grow(&mut self, _: &SplitterGrow, _: &mut Window, cx: &mut Context<Self>) {
        self.set_sidebar_width(self.sidebar_width + 16.0, true, cx);
    }

    fn on_splitter_shrink_fast(
        &mut self,
        _: &SplitterShrinkFast,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_sidebar_width(self.sidebar_width - 48.0, true, cx);
    }

    fn on_splitter_grow_fast(
        &mut self,
        _: &SplitterGrowFast,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_sidebar_width(self.sidebar_width + 48.0, true, cx);
    }

    fn on_splitter_min(&mut self, _: &SplitterMin, _: &mut Window, cx: &mut Context<Self>) {
        self.set_sidebar_width(MIN_SIDEBAR_WIDTH, true, cx);
    }

    fn on_splitter_max(&mut self, _: &SplitterMax, _: &mut Window, cx: &mut Context<Self>) {
        self.set_sidebar_width(MAX_SIDEBAR_WIDTH, true, cx);
    }

    fn on_splitter_reset(&mut self, _: &SplitterReset, _: &mut Window, cx: &mut Context<Self>) {
        self.set_sidebar_width(DEFAULT_SIDEBAR_WIDTH, true, cx);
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
                self.refresh_selected_in_place(cx);
            } else {
                self.sync_stats_active(cx);
            }
        } else {
            self.cancel_luck_task(cx);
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

    fn refresh_selected_in_place(&mut self, cx: &mut Context<Self>) {
        if self.selection.is_none() {
            return;
        }
        self.load_selected_details(cx);
        self.load_selected_matches(cx);
        self.stats_stale = self.stats_view.is_some();
        self.insights_stale = self.insights_view.is_some();
        self.sync_tab_views(cx);
        self.sync_stats_active(cx);
    }

    /// Refreshes the directory and selected player immediately when visible, or
    /// marks the workspace dirty so the next visit reloads fresh data.
    pub fn mark_dirty_or_refresh(&mut self, cx: &mut Context<Self>) {
        if self.visible {
            self.dirty = false;
            self.reload_directory(cx);
            self.refresh_selected_in_place(cx);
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

    pub fn can_go_back(&self) -> bool {
        self.history_index.is_some_and(|idx| idx > 0)
    }

    pub fn can_go_forward(&self) -> bool {
        self.history_index
            .is_some_and(|idx| idx + 1 < self.history.len())
    }

    /// Navigates backward in the Players selection history.
    pub fn navigate_back(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(idx) = self.history_index
            && idx > 0
        {
            let next_idx = idx - 1;
            self.revisit(next_idx, cx);
        }
    }

    /// Navigates forward in the Players selection history.
    pub fn navigate_forward(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(idx) = self.history_index
            && idx + 1 < self.history.len()
        {
            let next_idx = idx + 1;
            self.revisit(next_idx, cx);
        }
    }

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
        if self.players_loading || self.players.is_empty() {
            return;
        }
        let current_pos = match self.selection {
            Some(PlayerSelection::Real(pid)) => {
                self.players.iter().position(|hit| hit.profile.id == pid)
            }
            _ => None,
        };
        let target_idx = match event.keystroke.key.as_str() {
            "up" => Some(current_pos.map_or(0, |i| i.saturating_sub(1))),
            // When a virtual or off-page profile is selected (`current_pos == None`),
            // Down selects `players[0]` instead of skipping straight to `players[1]`.
            "down" => Some(current_pos.map_or(0, |i| (i + 1).min(self.players.len() - 1))),
            "home" => Some(0),
            "end" => Some(self.players.len() - 1),
            "enter" => Some(current_pos.unwrap_or(0)),
            _ => None,
        };
        if let Some(next) = target_idx
            && let Some(hit) = self.players.get(next)
        {
            let pid = hit.profile.id;
            let selection = PlayerSelection::Real(pid);
            if self.selection != Some(selection) {
                self.push_visit(selection, cx);
                self.switch_to(selection, None, event.keystroke.key != "enter", cx);
            }
            self.list_scroll.scroll_to_item(next);
            cx.stop_propagation();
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
            let res = read_task.await;
            let _ = this.update(cx, |ws, cx| {
                ws.virtuals_loading = false;
                let (vps_res, dbs_res) = match res {
                    Ok(lists) => lists,
                    Err(err) => {
                        ws.error_message = Some(format_task_interruption(locale, &err).into());
                        ws.select_initial_if_ready(cx);
                        cx.notify();
                        return;
                    }
                };
                if let Ok(dbs) = dbs_res {
                    ws.databases = dbs;
                    if let Some((view, _)) = &ws.stats_view {
                        let dbs_clone = ws.databases.clone();
                        view.update(cx, |view, cx| view.set_databases(dbs_clone, cx));
                    }
                    if let Some((view, _)) = &ws.insights_view {
                        let dbs_clone = ws.databases.clone();
                        view.update(cx, |view, cx| view.set_databases(dbs_clone, cx));
                    }
                }
                match vps_res {
                    Ok(list) => {
                        ws.virtuals = list.items;
                        ws.sync_tab_views(cx);
                    }
                    Err(err) => {
                        ws.error_message = Some(format_domain_error(locale, &err).into());
                    }
                }
                ws.select_initial_if_ready(cx);
                cx.notify();
            });
        }));
    }

    // Either list can finish first. Wait for the preferred virtual profile
    // before falling back to the first real player on the current page.
    fn select_initial_if_ready(&mut self, cx: &mut Context<Self>) {
        if self.selection.is_some() || self.virtuals_loading {
            return;
        }
        if let Some(initial) = choose_initial_selection(&self.virtuals) {
            self.select_entry(initial, cx);
        } else if !self.players_loading
            && let Some(first) = self.players.first()
        {
            self.select_entry(PlayerSelection::Real(first.profile.id), cx);
        }
    }

    fn load_players(&mut self, cx: &mut Context<Self>) {
        self.search_delay = None;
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
            let res = format_facade_task_result(locale, read_task.await);
            let _ = this.update(cx, |ws, cx| {
                ws.players_loading = false;
                let requested_first = std::mem::take(&mut ws.open_first);
                match res {
                    Ok(page) => {
                        ws.players_total = page.total.unwrap_or(page.items.len() as i64);
                        ws.players = page.items;
                        ws.load_shortcuts(cx);
                        if requested_first && let Some(first) = ws.players.first() {
                            ws.select_entry(PlayerSelection::Real(first.profile.id), cx);
                        }
                        ws.select_initial_if_ready(cx);
                    }
                    Err(err) => {
                        ws.error_message = Some(err.into());
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn select_entry(&mut self, selection: PlayerSelection, cx: &mut Context<Self>) {
        if self.selection == Some(selection) {
            return;
        }
        self.push_visit(selection, cx);
        self.switch_to(selection, None, false, cx);
    }

    /// Shows one detail sub-tab, creating its view for the selected player and persisting the tab.
    pub fn set_detail_tab(&mut self, tab: DetailTab, cx: &mut Context<Self>) {
        if self.detail_tab != tab {
            self._analyze_unrated_task = None;
            self.analyzing_unrated = false;
            self.pending_bulk_analysis = None;
            self.detail_tab = tab;
            if tab == DetailTab::Profile && self.details.is_some() {
                self.load_profile_targets(false, cx);
            }
            self.restore_offset = None;
            if tab == DetailTab::Profile && self.matches_dirty {
                self.load_selected_matches(cx);
            }
            self.detail_scroll.set_offset(Default::default());
            self.persist_players_prefs(cx);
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
        let mut seen = std::collections::HashSet::new();
        let mut choices: Vec<CompareChoice> = Vec::new();
        for choice in virtuals.chain(self.recent_profiles.iter().cloned()) {
            if Some(choice.player) != current && seen.insert(choice.player) {
                choices.push(choice);
            }
        }
        choices
    }

    fn known_name_for(&self, selection: PlayerSelection) -> Option<SharedString> {
        match selection {
            PlayerSelection::Virtual(id) => self
                .virtuals
                .iter()
                .find(|v| v.id == id)
                .map(|v| v.name.clone().into()),
            PlayerSelection::Real(id) => self
                .players
                .iter()
                .find(|h| h.profile.id == id)
                .map(|h| {
                    if h.name_platforms.is_empty() {
                        h.profile.display_name.clone().into()
                    } else {
                        format!(
                            "{} · {}",
                            h.profile.display_name,
                            h.name_platforms.join(", ")
                        )
                        .into()
                    }
                })
                .or_else(|| {
                    self.recent_profiles
                        .iter()
                        .find(|c| c.player == insight_player(selection))
                        .map(|c| c.name.clone())
                }),
        }
    }

    fn reset_tab_views(&mut self) {
        self._report_observer = None;
        self.stats_view = None;
        self.insights_view = None;
        self.stats_stale = false;
        self.insights_stale = false;
        self.insight_filter.opponent = None;
        self.insight_filter.added_after = None;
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
                let view = cx.new(|cx| {
                    PlayerStatsView::new(
                        player,
                        history,
                        filter,
                        databases,
                        self.detail_scroll.clone(),
                        cx,
                    )
                });
                let sub = cx.subscribe(&view, |ws, _, event, cx| ws.on_detail_event(event, cx));
                self.stats_view = Some((view, sub));
            }
            DetailTab::Insights if self.insights_view.is_none() => {
                let choices = self.compare_choices();
                let databases = self.databases.clone();
                let player_name = self.details.as_ref().map(|d| d.display_name().to_owned());
                let view = cx.new(|cx| {
                    PlayerInsightsView::new(
                        player,
                        player_name,
                        filter,
                        databases,
                        choices,
                        self.detail_scroll.clone(),
                        cx,
                    )
                });
                let sub = cx.subscribe(&view, |ws, _, event, cx| ws.on_detail_event(event, cx));
                if let Some(focus) = self.restore_focus.take() {
                    view.update(cx, |v, _| v.focus = focus);
                }
                self.insights_view = Some((view, sub));
            }
            _ => {}
        }
        if self.detail_tab == DetailTab::Stats
            && let Some((view, _)) = &self.stats_view
        {
            view.update(cx, |v, cx| {
                if self.stats_stale && v.filter() == filter {
                    v.reload(cx);
                } else {
                    v.set_filter(filter, cx);
                }
            });
            self.stats_stale = false;
        }
        self.sync_stats_active(cx);
        if let Some((view, _)) = &self.insights_view {
            if self.detail_tab == DetailTab::Insights {
                view.update(cx, |v, cx| {
                    if self.insights_stale && v.filter_matches(filter) {
                        v.reload(cx);
                    } else {
                        v.set_filter(filter, cx);
                    }
                });
                self.insights_stale = false;
            }
            let choices = self.compare_choices();
            let dbs = self.databases.clone();
            let pname = self.details.as_ref().map(|d| d.display_name().to_owned());
            view.update(cx, |view, cx| {
                view.set_sidebar_width(self.sidebar_width, cx);
                view.set_compare_choices(choices, cx);
                view.set_databases(dbs, cx);
                if pname.is_some() {
                    view.set_player_name(pname, cx);
                }
            });
        }
        // The header owns Export and the scroll handle. Wake it when the
        // visible report finishes or its comparison changes.
        let mut ready = self.export_ready(cx);
        self._report_observer = match self.detail_tab {
            DetailTab::Profile => None,
            DetailTab::Stats => self.stats_view.as_ref().map(|(v, _)| {
                cx.observe(v, move |ws, _, cx| {
                    let next = ws.export_ready(cx);
                    if next != ready {
                        ready = next;
                        cx.notify();
                    }
                })
            }),
            DetailTab::Insights => self.insights_view.as_ref().map(|(v, _)| {
                cx.observe(v, move |ws, _, cx| {
                    let next = ws.export_ready(cx);
                    if next != ready {
                        ready = next;
                        cx.notify();
                    }
                })
            }),
        };
    }

    fn cancel_luck_task(&mut self, cx: &mut Context<Self>) {
        self._luck_task = None;
        if let Some((view, _)) = &self.insights_view {
            view.update(cx, |view, cx| view.set_luck_calculating(false, cx));
        }
    }

    fn start_background_luck_calculation(&mut self, cx: &mut Context<Self>) {
        let Some(selection) = self.selection else {
            return;
        };
        // If Stats tab is currently active, delegate to stats_view directly.
        if self.detail_tab == DetailTab::Stats
            && let Some((view, _)) = &self.stats_view
        {
            view.update(cx, |view, cx| view.start_luck_calculation(cx));
            return;
        }
        let player = insight_player(selection);
        let query = self.insight_filter.query(player);
        let locale = current_locale(cx);
        if let Some((view, _)) = &self.insights_view {
            view.update(cx, |view, cx| view.set_luck_calculating(true, cx));
        }
        self.run_luck_batch(query, locale, cx);
    }

    fn run_luck_batch(
        &mut self,
        query: neondojo::player_insights::PlayerStatsQuery,
        locale: Locale,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = spawn_facade_write(cx, move |facade| async move {
            let progress = facade.calculate_player_luck(query, LUCK_BATCH).await?;
            facade
                .get_player_luck(query)
                .await
                .map(|luck| (progress, luck))
        }) else {
            self.cancel_luck_task(cx);
            return;
        };
        self._luck_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |ws, cx| match result {
                Ok(Ok((
                    LuckProgress {
                        calculated,
                        pending,
                    },
                    luck,
                ))) => {
                    let done = luck.points.len();
                    let average = (done > 0)
                        .then(|| luck.points.iter().map(|pt| pt.net()).sum::<f64>() / done as f64);
                    let keep_going = calculated > 0
                        && pending > 0
                        && ws.visible
                        && ws.detail_tab == DetailTab::Insights;
                    if let Some((view, _)) = &ws.insights_view {
                        view.update(cx, |v, cx| {
                            v.update_luck(ws.insight_filter, average, done, luck.pending, cx);
                            v.set_luck_calculating(keep_going, cx);
                        });
                    }
                    if let Some((view, _)) = &ws.stats_view {
                        view.update(cx, |v, cx| v.apply_luck(ws.insight_filter, luck, cx));
                    }
                    if keep_going {
                        ws.run_luck_batch(query, locale, cx);
                    } else {
                        ws._luck_task = None;
                    }
                    cx.notify();
                }
                Ok(Err(err)) => {
                    ws.cancel_luck_task(cx);
                    ws.error_message = Some(format_domain_error(locale, &err).into());
                    cx.notify();
                }
                Err(err) => {
                    ws.cancel_luck_task(cx);
                    ws.error_message = Some(err.to_string().into());
                    cx.notify();
                }
            });
        }));
    }

    fn on_detail_event(&mut self, event: &PlayerDetailEvent, cx: &mut Context<Self>) {
        match event {
            PlayerDetailEvent::OpenPlayer(selection) => self.select_entry(*selection, cx),
            PlayerDetailEvent::OpenMatch(match_id) => {
                self.open_match(*match_id, cx);
            }
            PlayerDetailEvent::CompareWith(selection) => {
                let known_name = self.known_name_for(*selection);
                self.set_detail_tab(DetailTab::Insights, cx);
                if let Some((view, _)) = &self.insights_view {
                    let sel = *selection;
                    view.update(cx, |view, cx| {
                        view.set_compare_target(sel, known_name, cx);
                    });
                }
            }
            PlayerDetailEvent::AnalyzeUnrated(ids) => {
                if !ids.is_empty() {
                    self.pending_bulk_analysis = Some(ids.clone());
                    cx.notify();
                }
            }
            PlayerDetailEvent::LuckUpdated(filter, avg, done, pending) => {
                if let Some((v, _)) = &self.insights_view {
                    v.update(cx, |v, cx| {
                        v.update_luck(*filter, *avg, *done, *pending, cx)
                    });
                }
            }
            PlayerDetailEvent::SearchDecisions(preset) => {
                cx.emit(WorkspaceEvent::SearchDecisions(preset.clone()));
            }
            PlayerDetailEvent::StartLuckCalculation => {
                self.start_background_luck_calculation(cx);
            }
            PlayerDetailEvent::PrefChanged(update) => {
                if cx.has_global::<LocalUiState>() {
                    cx.update_global::<LocalUiState, _>(|state, _| {
                        match update {
                            PlayersPrefUpdate::DicePhase(v) => state.players.dice_phase = v.clone(),
                            PlayersPrefUpdate::LuckMode(v) => state.players.luck_mode = v.clone(),
                            PlayersPrefUpdate::RankingMode(v) => {
                                state.players.ranking_mode = v.clone()
                            }
                            PlayersPrefUpdate::RadarCapped(v) => state.players.radar_capped = *v,
                        }
                        #[cfg(not(test))]
                        state.save_debounced(LocalUiState::default_path());
                    });
                }
            }
            PlayerDetailEvent::Workspace(event) => cx.emit((**event).clone()),
            PlayerDetailEvent::FilterChanged(filter) => {
                self.pending_bulk_analysis = None;
                self._analyze_unrated_task = None;
                self.analyzing_unrated = false;
                self.insight_filter = *filter;
                self.persist_players_prefs(cx);
                self.cancel_luck_task(cx);
                // The sibling consumes the new selection on activation.
                self.sync_tab_views(cx);
            }
        }
    }

    fn open_match(&self, match_id: Uuid, cx: &mut Context<Self>) {
        cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
            match_id,
            game_no: None,
            position_id: None,
            decision_no: None,
        });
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
        let folder = Self::xg_folder(cx);
        let Some(read_task) = spawn_facade_read(cx, move |facade| async move {
            let details = match selection {
                PlayerSelection::Real(id) => facade
                    .get_player_summary(id)
                    .await
                    .map(SelectedDetails::Real),
                PlayerSelection::Virtual(id) => facade
                    .get_virtual_profile(id)
                    .await
                    .map(SelectedDetails::Virtual),
            }?;
            let reference = match folder {
                Some(folder) => facade.xg_reference(folder, details.rating_history()).await,
                None => Ok(XgReference::default()),
            };
            Ok((details, reference))
        }) else {
            return;
        };
        self.details_loading = true;
        self.error_message = None;
        cx.notify();

        self._details_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read_task.await);
            let _ = this.update(cx, |ws, cx| {
                ws.details_loading = false;
                match res {
                    Ok((det, reference)) => {
                        ws.xg_reference = reference.unwrap_or_else(|err| {
                            ws.error_message = Some(format_domain_error(locale, &err).into());
                            XgReference::default()
                        });
                        ws.update_rating_views(&det, cx);
                        ws.details = Some(det);
                    }
                    Err(err) => {
                        ws.error_message = Some(err.into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn update_rating_views(&mut self, details: &SelectedDetails, cx: &mut Context<Self>) {
        self.comparison_task = None;
        if self.comparison.shared {
            let comparison = self.comparison.calculate(details, &self.xg_reference);
            self.apply_comparison(comparison, cx);
        }
        let history = details.rating_history();
        self.rated_matches = history
            .iter()
            .map(|point| point.match_id)
            .collect::<std::collections::HashSet<_>>()
            .len();
        self.profile_targets = None;
        self._analyze_unrated_task = None;
        self.analyzing_unrated = false;
        if self.detail_tab == DetailTab::Profile {
            self.load_profile_targets(false, cx);
        }
        let choice = details.compare_choice();
        self.recent_profiles
            .retain(|other| other.player != choice.player);
        self.recent_profiles.insert(0, choice);
        self.recent_profiles.truncate(RECENT_PROFILES);
        if let Some((view, _)) = &self.stats_view {
            let history = history.to_vec();
            view.update(cx, |view, cx| view.set_history(history, cx));
        }
        if let Some((view, _)) = &self.insights_view {
            let pname = Some(details.display_name().to_owned());
            let choices = self.compare_choices();
            view.update(cx, |view, cx| {
                view.set_player_name(pname, cx);
                view.set_sidebar_width(self.sidebar_width, cx);
                view.set_compare_choices(choices, cx);
            });
        }
    }

    fn match_query(&self, selection: PlayerSelection, cx: &App) -> LibraryQuery {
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
            comparison_match_ids: self
                .comparison
                .shared
                .then(|| self.shared_ratings.match_ids.clone()),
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

        query
    }

    fn last_matches_page(&self) -> usize {
        (self.matches_total.max(0) as usize)
            .div_ceil(self.matches_page_size)
            .max(1)
    }

    fn load_selected_matches(&mut self, cx: &mut Context<Self>) {
        if self.comparison_task.is_some() {
            return;
        }
        self.matches_dirty = self.detail_tab != DetailTab::Profile;
        if self.matches_dirty {
            self._matches_task = None;
            self.matches_loading = false;
            return;
        }
        let Some(selection) = self.selection else {
            self.matches.clear();
            self.matches_total = 0;
            return;
        };
        let query = self.match_query(selection, cx);
        let locale = current_locale(cx);
        let Some(read_task) = spawn_facade_read(cx, move |facade| async move {
            facade.search_matches(query).await
        }) else {
            return;
        };
        self.matches_loading = true;
        cx.notify();

        self._matches_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read_task.await);
            let _ = this.update(cx, |ws, cx| {
                ws.matches_loading = false;
                match res {
                    Ok(page) => {
                        ws.matches_total = page.total.unwrap_or(page.items.len() as i64);
                        ws.matches = page.items;
                        let last = ws.last_matches_page();
                        if ws.matches_page > last {
                            ws.matches_page = last;
                            ws.load_selected_matches(cx);
                        }
                    }
                    Err(err) => {
                        ws.error_message = Some(err.into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn start_analyze_unrated(&mut self, cx: &mut Context<Self>) {
        if self.detail_tab == DetailTab::Profile
            && let Some(ids) = &self.profile_targets
        {
            if !ids.is_empty() {
                self.pending_bulk_analysis = Some(ids.clone());
                cx.notify();
            }
            return;
        }
        self.load_profile_targets(true, cx);
    }

    fn load_profile_targets(&mut self, open: bool, cx: &mut Context<Self>) {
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
        self.profile_targets = None;
        if open {
            self.status_notice = None;
            self.error_message = None;
        }
        cx.notify();

        self._analyze_unrated_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read_task.await);
            let _ = this.update(cx, |ws, cx| {
                ws.analyzing_unrated = false;
                if ws.selection != Some(selection) {
                    return;
                }
                match res {
                    Ok(ids) if !open => ws.profile_targets = Some(ids),
                    Ok(match_ids) if match_ids.is_empty() => {
                        ws.status_notice =
                            Some(I18n::t(locale, "player-directory", "nothingToAnalyze").into());
                    }
                    Ok(match_ids) => {
                        // Queue the in-place Bulk Analysis modal so the user stays in Players.
                        ws.pending_bulk_analysis = Some(match_ids);
                    }
                    Err(err) => {
                        ws.error_message = Some(err.into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn set_my_player_profile(&mut self, vp_id: Uuid, cx: &mut Context<Self>) {
        if self.setting_my_profile {
            return;
        }
        let locale = current_locale(cx);
        let Some(write_task) = spawn_facade_write(cx, move |facade| async move {
            facade.set_my_player_profile(Some(vp_id)).await
        }) else {
            return;
        };
        self.setting_my_profile = true;
        self.error_message = None;
        cx.notify();

        self._set_my_profile_task = Some(cx.spawn(async move |this, cx| {
            let res = write_task.await;
            let _ = this.update(cx, |ws, cx| {
                ws.setting_my_profile = false;
                match res {
                    Ok(Ok(_)) => {
                        for vp in &mut ws.virtuals {
                            vp.is_me = vp.id == vp_id;
                        }
                        if let Some(SelectedDetails::Virtual(v)) = &mut ws.details
                            && v.profile.id == vp_id
                        {
                            v.profile.is_me = true;
                        }
                        ws.status_notice =
                            Some(I18n::t(locale, "virtual-player", "applyMyProfile").into());
                        cx.emit(WorkspaceEvent::MyPlayerProfileChanged);
                        ws.load_virtuals_and_databases(cx);
                        ws.load_selected_details(cx);
                    }
                    Ok(Err(err)) => {
                        ws.error_message = Some(format_domain_error(locale, &err).into());
                    }
                    Err(err) => {
                        ws.error_message = Some(err.to_string().into());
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
        self.push_visit(sel, cx);
        if self.selection != Some(sel) {
            self.comparison = ComparisonFilter::default();
            self.shared_ratings = RatingComparison::default();
        }
        self.selection = Some(sel);
        let wrapped = SelectedDetails::Real(details);
        self.reset_tab_views();
        self.xg_reference = XgReference::default();
        self.update_rating_views(&wrapped, cx);
        self.details = Some(wrapped);
        self.sync_tab_views(cx);
        if Self::xg_folder(cx).is_some() {
            self.load_selected_details(cx);
        }
        self.load_players(cx);
        self.load_virtuals_and_databases(cx);
        cx.notify();
    }

    pub(crate) fn on_player_merged(
        &mut self,
        source_id: Uuid,
        details: PlayerDetails,
        cx: &mut Context<Self>,
    ) {
        self.forget_profile(
            PlayerSelection::Real(source_id),
            Some(details.profile.id),
            cx,
        );
        let locale = current_locale(cx);
        self.status_notice = Some(I18n::t(locale, "player-directory", "merged").into());
        self.on_player_updated(details, cx);
        self.load_selected_matches(cx);
    }

    pub(crate) fn on_member_added_to_virtual(&mut self, profile_id: Uuid, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        self.status_notice = Some(I18n::t(locale, "player-directory", "saved").into());
        self.load_virtuals_and_databases(cx);
        self.load_players(cx);
        if self.selection == Some(PlayerSelection::Real(profile_id)) {
            self.load_selected_details(cx);
        }
        cx.notify();
    }

    pub(crate) fn on_bulk_analysis_submitted(
        &mut self,
        accepted_count: usize,
        cx: &mut Context<Self>,
    ) {
        let locale = current_locale(cx);
        self.status_notice = Some(
            I18n::format(
                locale,
                "library",
                "analysisAccepted",
                &[("count", Param::from(accepted_count as i64))],
            )
            .into(),
        );
        self.profile_targets = None;
        if self.detail_tab == DetailTab::Profile {
            self.load_profile_targets(false, cx);
        }
        cx.emit(WorkspaceEvent::AnalysisJobChanged {
            match_id: None,
            active_jobs: accepted_count,
        });
        cx.notify();
    }

    pub(crate) fn on_virtual_profile_saved(
        &mut self,
        details: VirtualPlayerDetails,
        cx: &mut Context<Self>,
    ) {
        let sel = PlayerSelection::Virtual(details.profile.id);
        self.push_visit(sel, cx);
        if self.selection != Some(sel) {
            self.comparison = ComparisonFilter::default();
            self.shared_ratings = RatingComparison::default();
        }
        self.selection = Some(sel);
        let wrapped = SelectedDetails::Virtual(details);
        self.reset_tab_views();
        self.xg_reference = XgReference::default();
        self.update_rating_views(&wrapped, cx);
        self.details = Some(wrapped);
        self.sync_tab_views(cx);
        if Self::xg_folder(cx).is_some() {
            self.load_selected_details(cx);
        }
        self.load_virtuals_and_databases(cx);
        self.load_players(cx);
        self.load_selected_matches(cx);
        cx.notify();
    }

    pub(crate) fn on_virtual_profile_deleted(&mut self, deleted_id: Uuid, cx: &mut Context<Self>) {
        if self.selection == Some(PlayerSelection::Virtual(deleted_id)) {
            self.comparison_task = None;
            self._details_task = None;
            self._matches_task = None;
            self._selection_task = None;
            self.selection = None;
            self.details = None;
            self.reset_tab_views();
            self.matches.clear();
        }
        self.virtuals.retain(|v| v.id != deleted_id);
        self.forget_profile(PlayerSelection::Virtual(deleted_id), None, cx);
        if self.selection.is_none()
            && let Some(next) = choose_initial_selection(&self.virtuals)
        {
            self.select_entry(next, cx);
        }
        self.load_virtuals_and_databases(cx);
        self.load_players(cx);
        cx.notify();
    }

    /// Renders the top Virtual Profiles strip ONLY when at least one virtual profile exists.
    fn render_virtual_strip(
        &self,
        p: NeonPalette,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        if self.virtuals.is_empty() {
            return None;
        }
        let entity = cx.entity().clone();
        let create_ent = entity.clone();

        let mut cards = div().h_flex().items_center().gap(px(8.0)).flex_wrap();
        let primary = choose_initial_selection(&self.virtuals);
        for vp in self
            .virtuals
            .iter()
            .filter(|v| Some(PlayerSelection::Virtual(v.id)) == primary)
        {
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
                .px(px(10.0))
                .py(px(5.0))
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
                        .max_w(px(180.))
                        .truncate()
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
                            .child(I18n::t(locale, "player-directory", "myProfileBadge")),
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

        Some(
            div()
                .id("virtual-player-strip")
                .test_support()
                .h_flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .flex_wrap()
                .px(px(16.0))
                .py(px(8.0))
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
                        .child(cards)
                        .when(self.virtuals.len() > 1, |row| {
                            let choices = self
                                .virtuals
                                .iter()
                                .map(|v| CompareChoice {
                                    player: insight_player(PlayerSelection::Virtual(v.id)),
                                    name: v.name.clone().into(),
                                })
                                .collect();
                            row.child(div().w(px(215.)).child(self.profile_picker(
                                "virtual-overflow",
                                "moreVirtual",
                                choices,
                                locale,
                                window,
                                cx,
                            )))
                        }),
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
                .into_any_element(),
        )
    }

    fn render_master_list(
        &self,
        p: NeonPalette,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity().clone();
        let create_ent = entity.clone();
        let shortcuts = self.shortcuts(locale, window, cx);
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
            .track_scroll(&self.list_scroll)
            .tab_index(0)
            .border_1()
            .border_color(gpui_kit::hsla(0.0, 0.0, 0.0, 0.0))
            .focus_visible(move |s| s.border_2().border_color(p.accent))
            .on_key_down(cx.listener(Self::handle_list_key_down))
            .v_flex()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll();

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
                let hover_bg = if selected { p.selected } else { p.surface_alt };
                let ent = entity.clone();
                let compare_entity = entity.clone();
                let sub_meta = directory::hit_context(hit, locale);
                let compact = self.directory.compact;
                let entry = self.entries.get(&pid);

                rows = rows.child(
                    gpui_kit::base::Button::new(SharedString::from(format!("player-row-{pid}")))
                        .items_stretch()
                        .tab_stop(false)
                        .aria_selected(selected)
                        .v_flex()
                        .gap(px(2.0))
                        .px(px(10.0))
                        .py(px(if compact { 2. } else { 6. }))
                        .border_b_1()
                        .border_l_2()
                        .border_color(if selected {
                            p.accent
                        } else {
                            p.border.opacity(0.45)
                        })
                        .bg(if selected { p.selected } else { p.surface })
                        .hover(move |s| s.bg(hover_bg))
                        .cursor_pointer()
                        .on_click(move |_, window, cx| {
                            ent.update(cx, |ws, cx| {
                                if ws.players_loading {
                                    return;
                                }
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
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .h_flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_label()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.text)
                                                .child(hit.profile.display_name.clone()),
                                        )
                                        .when_some(
                                            hit.profile
                                                .country_code
                                                .as_deref()
                                                .and_then(country_for_code),
                                            |row, country| {
                                                row.child(
                                                    div()
                                                        .flex_none()
                                                        .text_micro()
                                                        .text_color(p.muted)
                                                        .child(format!(
                                                            "{} {}",
                                                            country.flag(),
                                                            country.alpha3
                                                        )),
                                                )
                                            },
                                        ),
                                )
                                .when_some(hit.profile.virtual_profile.as_ref(), |this, vp| {
                                    this.child(
                                        div()
                                            .flex_none()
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
                                .when(compact, |row| {
                                    row.child(format_int(locale, hit.profile.match_count))
                                        .when_some(entry.and_then(|e| e.profile_pr), |row, pr| {
                                            row.child(format!(
                                                "{} {}",
                                                I18n::t(locale, "player-directory", "manualRating"),
                                                profile_pr(locale, pr)
                                            ))
                                        })
                                        .when_some(
                                            entry.and_then(|e| e.last_active),
                                            |row, date| {
                                                row.child(crate::i18n::format_match_date_medium(
                                                    locale, date,
                                                ))
                                            },
                                        )
                                })
                                .when(!compact, |row| {
                                    row.child(I18n::format(
                                        locale,
                                        "player-directory",
                                        "counts",
                                        &[
                                            ("matches", Param::from(hit.profile.match_count)),
                                            ("games", Param::from(hit.profile.game_count)),
                                        ],
                                    ))
                                }),
                        )
                        .when(
                            !selected
                                && self.detail_tab == DetailTab::Insights
                                && self.selection.is_some(),
                            |el| {
                                let compare = ActionButton::new(SharedString::from(format!(
                                    "compare-player-{pid}"
                                )))
                                .label(I18n::t(locale, "player-insights", "compareShort"))
                                .palette(p)
                                .ghost()
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    compare_entity.update(cx, |v, cx| {
                                        v.on_detail_event(
                                            &PlayerDetailEvent::CompareWith(PlayerSelection::Real(
                                                pid,
                                            )),
                                            cx,
                                        )
                                    });
                                });
                                if compact {
                                    return el.child(compare);
                                }
                                // Beside the counts, so opening Insights does not
                                // stretch every row and move the list.
                                el.relative().child(
                                    div()
                                        .absolute()
                                        .right(px(4.0))
                                        .bottom(px(2.0))
                                        .child(compare),
                                )
                            },
                        )
                        .when_some(sub_meta, |this, meta| {
                            this.child(
                                div()
                                    .text_micro()
                                    .text_color(p.muted)
                                    .truncate()
                                    .child(meta),
                            )
                        }),
                );
            }
        }

        let page_ent = entity.clone();
        div()
            .id("players-sidebar")
            .test_support()
            .v_flex()
            .w(px(self.sidebar_width))
            .min_w(px(MIN_SIDEBAR_WIDTH))
            .max_w(px(MAX_SIDEBAR_WIDTH))
            .flex_none()
            .h_full()
            .min_h(px(0.0))
            .bg(p.surface)
            .child(
                div()
                    .v_flex()
                    .gap(px(8.0))
                    .p(px(10.0))
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .h_flex()
                            .items_start()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .v_flex()
                                    .gap(px(1.0))
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .text_panel()
                                            .text_color(p.text)
                                            .truncate()
                                            .child(I18n::t(locale, "player-directory", "title")),
                                    )
                                    .child(
                                        div().text_meta().tabular_nums().text_color(p.muted).child(
                                            I18n::format(
                                                locale,
                                                "player-directory",
                                                "playerCount",
                                                &[("count", Param::from(self.players_total))],
                                            ),
                                        ),
                                    ),
                            )
                            .child(
                                ActionButton::new("players-compact")
                                    .icon(ActionIconName::Settings)
                                    .ghost()
                                    .dense_nav()
                                    .active(self.directory.compact)
                                    .tooltip(I18n::t(locale, "player-directory", "compactRows"))
                                    .palette(p)
                                    .on_click(cx.listener(|ws, _, _, cx| {
                                        ws.directory.compact = !ws.directory.compact;
                                        ws.save_directory(cx);
                                    })),
                            )
                            .child(
                                ActionButton::new("players-sidebar-new-virtual")
                                    .icon(ActionIconName::Add)
                                    .label(I18n::t(locale, "player-directory", "newVirtualShort"))
                                    .ghost()
                                    .palette(p)
                                    .on_click(move |_, window, cx| {
                                        open_create_virtual_profile_dialog(
                                            create_ent.clone(),
                                            window,
                                            cx,
                                        );
                                    }),
                            ),
                    )
                    .children(shortcuts)
                    .child(
                        div()
                            .capture_key_down(cx.listener(Self::search_key))
                            .child(Input::new(&self.search_input)),
                    )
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

    fn render_sidebar_splitter(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let sidebar_width = self.sidebar_width;
        div()
            .w(px(SIDEBAR_SPLITTER_WIDTH))
            .h_full()
            .flex_shrink_0()
            .relative()
            .h_flex()
            .items_center()
            .justify_center()
            .bg(p.bg)
            .child(
                vertical_splitter(
                    "players-sidebar-splitter",
                    &self.splitter_focus,
                    I18n::t(locale, "player-directory", "title"),
                    SIDEBAR_SPLITTER_WIDTH,
                    self.dragging_splitter,
                    p,
                )
                .on_action(cx.listener(Self::on_splitter_shrink))
                .on_action(cx.listener(Self::on_splitter_grow))
                .on_action(cx.listener(Self::on_splitter_shrink_fast))
                .on_action(cx.listener(Self::on_splitter_grow_fast))
                .on_action(cx.listener(Self::on_splitter_min))
                .on_action(cx.listener(Self::on_splitter_max))
                .on_action(cx.listener(Self::on_splitter_reset))
                .on_key_down(cx.listener(|ws, ev: &KeyDownEvent, _, cx| {
                    if ev.keystroke.key == "escape" && ws.dragging_splitter {
                        ws.dragging_splitter = false;
                        ws.set_sidebar_width(ws.drag_saved_width, true, cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |ws, ev: &MouseDownEvent, window, cx| {
                        ws.splitter_focus.focus(window, cx);
                        if ev.click_count >= 2 {
                            ws.on_splitter_reset(&SplitterReset, window, cx);
                            return;
                        }
                        ws.drag_saved_width = sidebar_width;
                        ws.dragging_splitter = true;
                        ws.drag_start_x = f32::from(ev.position.x);
                        ws.drag_start_width = sidebar_width;
                        cx.notify();
                    }),
                ),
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
            let name = self.selection.and_then(|s| self.known_name_for(s));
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
                .v_flex()
                .gap(px(8.))
                .when_some(name, |pane, name| {
                    pane.child(div().text_panel().text_color(p.text).child(name))
                })
                .when(error_banner.is_none(), |this| this.child(msg))
                .children(error_banner)
                .into_any_element();
        };

        let ratings = details.ratings();
        let (profile_id, title, match_count, rateable_count, game_count, is_virtual, is_me) =
            match details {
                SelectedDetails::Real(d) => (
                    d.profile.id,
                    d.profile.display_name.clone(),
                    d.profile.match_count,
                    d.rateable_match_count,
                    d.profile.game_count,
                    false,
                    false,
                ),
                SelectedDetails::Virtual(v) => (
                    v.profile.id,
                    v.profile.name.clone(),
                    v.profile.match_count,
                    v.profile.rateable_match_count,
                    v.profile.game_count,
                    true,
                    v.profile.is_me,
                ),
            };

        // Sticky Header Row 1 right-aligned actions
        let refresh_ent = entity.clone();
        let refresh_btn = ActionButton::new("players-action-refresh")
            .icon(ActionIconName::Refresh)
            .label(I18n::t(locale, "player-directory", "refresh"))
            .ghost()
            .palette(p)
            .on_click(move |_, _, cx| {
                refresh_ent.update(cx, |ws, cx| ws.mark_dirty_or_refresh(cx));
            });

        let pinned = self.directory.favorites.contains(&profile_id);
        let pin = ActionButton::new("players-favorite")
            .icon(ActionIconName::Bookmark)
            .ghost()
            .dense_nav()
            .active(pinned)
            .tooltip(I18n::t(
                locale,
                "player-directory",
                if pinned { "unpinProfile" } else { "pinProfile" },
            ))
            .palette(p)
            .on_click(cx.listener(move |ws, _, _, cx| {
                if pinned {
                    ws.directory.favorites.retain(|id| *id != profile_id);
                } else {
                    ws.directory.favorites.push(profile_id);
                }
                ws.save_directory(cx);
            }));
        let header_actions = match details {
            SelectedDetails::Real(d) => {
                let ent_edit = entity.clone();
                let ent_merge = entity.clone();
                let can_add_to_vp =
                    d.profile.virtual_profile.is_none() && !self.virtuals.is_empty();
                let pid = d.profile.id;
                let pname = d.profile.display_name.clone();
                let ent_add_vp = entity.clone();

                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(self.export_button(p, locale, cx))
                    .child(pin)
                    .child(refresh_btn)
                    .when(can_add_to_vp, |row| {
                        row.child(
                            ActionButton::new("player-action-add-to-virtual")
                                .icon(ActionIconName::Add)
                                .label(I18n::t(locale, "player-directory", "addToVirtual"))
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    open_add_to_virtual_profile_dialog(
                                        pid,
                                        pname.clone(),
                                        ent_add_vp.read(cx).virtuals.clone(),
                                        ent_add_vp.clone(),
                                        window,
                                        cx,
                                    );
                                }),
                        )
                    })
                    .child(
                        ActionButton::new("player-action-edit")
                            .icon(ActionIconName::Edit)
                            .label(I18n::t(locale, "player-directory", "editShort"))
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                let Some(SelectedDetails::Real(edit_det)) =
                                    ent_edit.read(cx).details.clone()
                                else {
                                    return;
                                };
                                if edit_det.profile.id != profile_id {
                                    return;
                                }
                                open_edit_player_dialog(edit_det, ent_edit.clone(), window, cx);
                            }),
                    )
                    .child(
                        ActionButton::new("player-action-merge")
                            .icon(ActionIconName::Merge)
                            .label(I18n::t(locale, "player-directory", "mergeShort"))
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                let Some(SelectedDetails::Real(merge_det)) =
                                    ent_merge.read(cx).details.clone()
                                else {
                                    return;
                                };
                                if merge_det.profile.id != profile_id {
                                    return;
                                }
                                open_merge_player_dialog(merge_det, ent_merge.clone(), window, cx);
                            }),
                    )
                    .into_any_element()
            }
            SelectedDetails::Virtual(v) => {
                let vp_id = v.profile.id;
                let show_set_me = !v.profile.is_me;
                let ent_me = entity.clone();
                let ent_add = entity.clone();
                let ent_ren = entity.clone();
                let ent_del = entity.clone();
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(self.export_button(p, locale, cx))
                    .child(pin)
                    .child(refresh_btn)
                    .when(show_set_me, |row| {
                        row.child(
                            ActionButton::new("vp-action-set-my-profile")
                                .icon(ActionIconName::Confirm)
                                .label(I18n::t(locale, "player-directory", "setMyProfile"))
                                .disabled(self.setting_my_profile)
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    ent_me.update(cx, |ws, cx| ws.set_my_player_profile(vp_id, cx));
                                }),
                        )
                    })
                    .child(
                        ActionButton::new("vp-action-add-member")
                            .icon(ActionIconName::Add)
                            .label(I18n::t(locale, "virtual-player", "addMember"))
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                let Some(SelectedDetails::Virtual(add_det)) =
                                    ent_add.read(cx).details.clone()
                                else {
                                    return;
                                };
                                if add_det.profile.id != profile_id {
                                    return;
                                }
                                open_add_virtual_member_dialog(
                                    add_det,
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
                                let Some(SelectedDetails::Virtual(ren_det)) =
                                    ent_ren.read(cx).details.clone()
                                else {
                                    return;
                                };
                                if ren_det.profile.id != profile_id {
                                    return;
                                }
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
                                let Some(SelectedDetails::Virtual(del_det)) =
                                    ent_del.read(cx).details.clone()
                                else {
                                    return;
                                };
                                if del_det.profile.id != profile_id {
                                    return;
                                }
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

        // Sticky Header Row 2: TextNavBar (Profile | Stats | Insights)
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

        let back_ent = entity.clone();
        let fwd_ent = entity.clone();
        let sticky_header = div()
            .id("players-sticky-header")
            .test_support()
            .v_flex()
            .flex_none()
            .gap(px(6.0))
            .px(px(20.0))
            .pt(px(12.0))
            .pb(px(0.0))
            .border_b_1()
            .border_color(p.border)
            .bg(p.surface)
            // Row 1: Back/Forward + Title + Badges + Counts + Right-aligned Actions
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .flex_wrap()
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .flex_wrap()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .child(
                                        ActionButton::new("players-nav-back")
                                            .icon(ActionIconName::Back)
                                            .tooltip(I18n::t(locale, "player-directory", "back"))
                                            .disabled(!self.can_go_back())
                                            .ghost()
                                            .dense_nav()
                                            .palette(p)
                                            .on_click(move |_, window, cx| {
                                                back_ent.update(cx, |ws, cx| {
                                                    ws.navigate_back(window, cx);
                                                });
                                            }),
                                    )
                                    .child(
                                        ActionButton::new("players-nav-forward")
                                            .icon(ActionIconName::Next)
                                            .tooltip(I18n::t(locale, "player-directory", "forward"))
                                            .disabled(!self.can_go_forward())
                                            .ghost()
                                            .dense_nav()
                                            .palette(p)
                                            .on_click(move |_, window, cx| {
                                                fwd_ent.update(cx, |ws, cx| {
                                                    ws.navigate_forward(window, cx);
                                                });
                                            }),
                                    ),
                            )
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
                                        I18n::t(locale, "player-directory", "profile")
                                    }),
                            )
                            .when(is_me, |this| {
                                this.child(
                                    div()
                                        .id("player-my-profile-badge")
                                        .test_support()
                                        .text_meta()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(p.accent)
                                        .text_color(p.accent_text)
                                        .child(I18n::t(
                                            locale,
                                            "player-directory",
                                            "myProfileBadge",
                                        )),
                                )
                            })
                            .child(div().text_meta().tabular_nums().text_color(p.muted).child(
                                I18n::format(
                                    locale,
                                    "player-directory",
                                    "counts",
                                    &[
                                        ("matches", Param::from(match_count)),
                                        ("games", Param::from(game_count)),
                                    ],
                                ),
                            )),
                    )
                    .child(header_actions),
            )
            // Row 2: TextNavBar
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(tab_bar)
                    .when(
                        self.detail_tab != DetailTab::Profile
                            && (!ratings.is_empty()
                                || self.insight_filter.rating_profile.is_some()),
                        |row| row.child(self.analysis_picker(ratings, locale, window, cx)),
                    ),
            );

        // Banners (shown below sticky header)
        let reload_ent = entity.clone();
        let has_banners = self.status_notice.is_some()
            || self.conflict_message.is_some()
            || error_banner.is_some();
        let banners = has_banners.then(|| {
            div()
                .v_flex()
                .flex_none()
                .gap(px(6.0))
                .px(px(20.0))
                .pt(px(10.0))
                .when_some(self.status_notice.clone(), |this, msg| {
                    this.child(
                        StatusBanner::new("players-status-notice", BannerKind::Success, msg)
                            .palette(p),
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
        });

        let tab_body = match self.detail_tab {
            DetailTab::Profile => {
                // Compact top Identity & Metadata card (Profile tab ONLY)
                let identity_section = match details {
                    SelectedDetails::Real(d) => {
                        let aliases_title = I18n::t(locale, "player-directory", "aliases");
                        let aliases = div()
                            .id("player-profile-aliases")
                            .test_support()
                            .role(gpui_kit::Role::Group)
                            .aria_label(aliases_title)
                            .v_flex()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_label()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.muted)
                                    .child(aliases_title),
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
                                                ws.select_entry(
                                                    PlayerSelection::Virtual(vp_id),
                                                    cx,
                                                );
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
                        let group_name = v.profile.name.clone();
                        let members_title = I18n::t(locale, "virtual-player", "includedProfiles");
                        let mut section = div()
                            .id("virtual-profile-members")
                            .test_support()
                            .role(gpui_kit::Role::Group)
                            .aria_label(members_title)
                            .v_flex()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_label()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.muted)
                                    .child(members_title),
                            );
                        if v.members.is_empty() {
                            section = section.child(
                                div().text_meta().text_color(p.muted).child(I18n::t(
                                    locale,
                                    "virtual-player",
                                    "noMembers",
                                )),
                            );
                        } else {
                            for member in &v.members {
                                let mid = member.id;
                                let ent_open = entity.clone();
                                let ent_rem = entity.clone();
                                // Properly interpolate `{name}` and `{group}` in removeMember tooltip!
                                let remove_tip = I18n::format(
                                    locale,
                                    "virtual-player",
                                    "removeMember",
                                    &[
                                        ("name", Param::from(member.display_name.clone())),
                                        ("group", Param::from(group_name.clone())),
                                    ],
                                );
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
                                                    gpui_kit::base::Button::new(
                                                        SharedString::from(format!(
                                                            "vp-member-open-{mid}"
                                                        )),
                                                    )
                                                    .cursor_pointer()
                                                    .text_meta()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(p.accent)
                                                    .on_click(move |_, _, cx| {
                                                        ent_open.update(cx, |ws, cx| {
                                                            ws.select_entry(
                                                                PlayerSelection::Real(mid),
                                                                cx,
                                                            );
                                                        });
                                                    })
                                                    .child(format!(
                                                        "{} ({})",
                                                        member.display_name,
                                                        format_int(locale, member.match_count)
                                                    )),
                                                )
                                                .child(
                                                    ActionButton::new(SharedString::from(format!(
                                                        "vp-member-remove-{mid}"
                                                    )))
                                                    .icon(ActionIconName::Close)
                                                    .tooltip(remove_tip)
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

                let identity_card = div()
                    .id("player-profile-identity-card")
                    .test_support()
                    .v_flex()
                    .gap(px(10.0))
                    .p(px(14.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .shadow(p.card_shadow())
                    .when_some(
                        match details {
                            SelectedDetails::Real(details) => {
                                render_profile_metadata(details, locale, p)
                            }
                            SelectedDetails::Virtual(_) => None,
                        },
                        |card, metadata| card.child(metadata),
                    )
                    .child(identity_section);

                // The count and modal share exactly the same eligible IDs.
                let unrated_remaining = self
                    .profile_targets
                    .as_ref()
                    .map_or(0, |ids| ids.len() as i64);
                let analyze_ent = entity.clone();

                let pr = |value: Option<f64>| {
                    value
                        .map(|v| profile_pr(locale, v))
                        .unwrap_or_else(|| "—".to_string())
                };
                let pr_section = div()
                    .v_flex()
                    .gap(px(10.0))
                    .p(px(14.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .shadow(p.card_shadow())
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
                            .when(!ratings.is_empty(), |row| {
                                row.child(div().text_meta().text_color(p.muted).child(
                                    I18n::format(
                                        locale,
                                        "player-directory",
                                        "coverage",
                                        &[
                                            ("rated", Param::from(self.rated_matches as i64)),
                                            ("total", Param::from(rateable_count)),
                                        ],
                                    ),
                                ))
                            })
                            .child(self.xg_control(locale, p, cx))
                            .when(unrated_remaining > 0, |this| {
                                this.child(
                                    ActionButton::new("player-analyze-unrated-btn")
                                        .icon(ActionIconName::Analysis)
                                        .label(I18n::format(
                                            locale,
                                            "player-directory",
                                            "analyzeProfile",
                                            &[("count", Param::from(unrated_remaining))],
                                        ))
                                        .tooltip(I18n::t(
                                            locale,
                                            "player-directory",
                                            "analyzeProfileHint",
                                        ))
                                        .disabled(self.analyzing_unrated)
                                        .palette(p)
                                        .on_click(move |_, _, cx| {
                                            analyze_ent
                                                .update(cx, |ws, cx| ws.start_analyze_unrated(cx));
                                        }),
                                )
                            }),
                    )
                    .when(Self::xg_folder(cx).is_some(), |section| {
                        section.child(
                            div()
                                .text_meta()
                                .text_color(p.muted)
                                .child(self.xg_status(locale)),
                        )
                    })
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
                    .when(!ratings.is_empty(), |card| {
                        card.child(self.rating_table(ratings, rateable_count, locale, p, cx))
                    });

                // Database-filtered & paginated Match List
                let matches_last_page = self.last_matches_page();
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
                    .shadow(p.card_shadow())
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
                            .child(
                                ActionButton::new("player-more-columns")
                                    .icon(ActionIconName::Settings)
                                    .ghost()
                                    .active(self.directory.match_details)
                                    .label(I18n::t(locale, "player-directory", "detailedHistory"))
                                    .palette(p)
                                    .on_click(cx.listener(|ws, _, _, cx| {
                                        ws.directory.match_details = !ws.directory.match_details;
                                        ws.save_directory(cx);
                                    })),
                            )
                            .child(db_bar),
                    );

                let layout = table::Layout::new(MATCHES_TABLE_ID, cx);
                let expanded = self.directory.match_details;
                let mut columns = vec![
                    (Fixed(96.), I18n::t(locale, "player-directory", "date")),
                    (Fill(80.), I18n::t(locale, "position-browser", "opponent")),
                    (
                        Fixed(110.),
                        I18n::t(locale, "player-directory", "matchFormat"),
                    ),
                    (Fixed(80.), I18n::t(locale, "library", "result")),
                    (Fixed(64.), I18n::t(locale, "player-directory", "prColumn")),
                ];
                if expanded {
                    columns.extend([
                        (Fixed(75.), I18n::t(locale, "player-directory", "oppPr")),
                        (Fixed(65.), I18n::t(locale, "player-directory", "prDiff")),
                        (
                            Fixed(150.),
                            I18n::t(locale, "player-directory", "eventName"),
                        ),
                        (
                            Fixed(175.),
                            I18n::t(locale, "player-directory", "sourceProfile"),
                        ),
                    ]);
                }
                columns.push((Fixed(90.), I18n::t(locale, "library", "actions")));
                let column_count = columns.len();
                for (i, (width, _)) in columns.iter_mut().enumerate() {
                    *width = layout.width(match_column_key(i, column_count), *width);
                }

                let cell = table::cells(&columns);
                let mut match_table = table::sized(
                    "player-matches-table",
                    p,
                    columns.iter().map(|(width, _)| *width),
                    6.,
                )
                .accessibility_label(I18n::t(locale, "player-directory", "matches"))
                .column_count(columns.len())
                .row_count(self.matches.len() + 1)
                .child(table::header("player-matches-header", p).children(
                    columns.iter().enumerate().map(|(index, (width, label))| {
                        let key = match_column_key(index, column_count);
                        let mut head = table::head(index + 1);
                        if matches!(key, 3..=7) {
                            head = head.h_flex().justify_end();
                        }
                        let head = if index < 5 {
                            let order = layout.sort().unwrap_or((0, true));
                            let descending = (order.0 == index).then_some(order.1);
                            let owner = entity.clone();
                            head.child(table::sort_button(
                                index,
                                label,
                                descending,
                                p,
                                move |_, cx| {
                                    table::update_preferences(
                                        "player-matches-table",
                                        cx,
                                        |prefs| {
                                            prefs.sort = Some(crate::local_state::TableSort::new(
                                                index.to_string(),
                                                descending == Some(false),
                                            ));
                                        },
                                    );
                                    owner.update(cx, |workspace, cx| {
                                        workspace.matches_page = 1;
                                        workspace.load_selected_matches(cx);
                                    });
                                },
                            ))
                        } else {
                            head.child(*label)
                        };
                        width.apply(layout.resize_head(head, key, p))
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
                        let ent_row_dbl = entity.clone();
                        let ent_row_key = entity.clone();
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
                        let delta = export::difference(m, &view);
                        let opp_cell = if !view.both_sides {
                            gpui_kit::base::Button::new(SharedString::from(format!(
                                "match-opp-{mid}"
                            )))
                            .justify_start()
                            .w_full()
                            .cursor_pointer()
                            .text_color(p.accent)
                            .font_weight(FontWeight::MEDIUM)
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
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

                        let row = table::activatable(
                            table::row(
                                SharedString::from(format!("player-match-row-{mid}")),
                                idx + 2,
                                p,
                            ),
                            p,
                        )
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.surface_alt))
                        .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, _, cx| {
                            if ev.click_count >= 2 {
                                ent_row_dbl.update(cx, |ws, cx| ws.open_match(mid, cx));
                            }
                        })
                        .on_key_down(move |ev: &KeyDownEvent, _, cx| {
                            if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                                ent_row_key.update(cx, |ws, cx| ws.open_match(mid, cx));
                                cx.stop_propagation();
                            }
                        });

                        match_table = match_table.child(
                            row.child(cell(1).tabular_nums().text_color(p.muted).child(date_text))
                                .child(cell(2).child(opp_cell))
                                .child(cell(3).text_color(p.text).child(format_text))
                                .child(
                                    cell(4)
                                        .text_right()
                                        .tabular_nums()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(score_color)
                                        .child(score_text),
                                )
                                .child(
                                    cell(5)
                                        .text_right()
                                        .tabular_nums()
                                        .text_color(p.text)
                                        .child(pr(view.player_pr)),
                                )
                                .when(expanded, |row| {
                                    row.child(
                                        cell(6)
                                            .text_right()
                                            .tabular_nums()
                                            .child(pr(view.opponent_pr)),
                                    )
                                    .child(
                                        cell(7).text_right().tabular_nums().child(
                                            delta
                                                .map(|d| {
                                                    format!(
                                                        "{}{}",
                                                        if d > 0. { "+" } else { "" },
                                                        format_decimal(locale, d, 2, 2)
                                                    )
                                                })
                                                .unwrap_or_else(|| "—".into()),
                                        ),
                                    )
                                    .child(
                                        cell(8).truncate().child(
                                            m.tournament.clone().unwrap_or_else(|| "—".into()),
                                        ),
                                    )
                                    .child(cell(9).truncate().child(export::source(m, locale)))
                                })
                                .child(
                                    cell(columns.len()).h_flex().justify_end().child(
                                        ActionButton::new(SharedString::from(format!(
                                            "player-open-match-{mid}"
                                        )))
                                        .icon(ActionIconName::Analysis)
                                        .label(I18n::t(locale, "player-directory", "openMatch"))
                                        .ghost()
                                        .palette(p)
                                        .on_click(
                                            move |_, _, cx| {
                                                cx.stop_propagation();
                                                ent_open
                                                    .update(cx, |ws, cx| ws.open_match(mid, cx));
                                            },
                                        ),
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

                div()
                    .id("players-detail-pane")
                    .test_support()
                    .track_scroll(&self.detail_scroll)
                    .v_flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .gap(px(14.0))
                    .p(px(20.0))
                    .child(identity_card)
                    .child(pr_section)
                    .child(match_section)
                    .into_any_element()
            }
            DetailTab::Stats => div()
                .id("players-detail-pane")
                .test_support()
                .v_flex()
                .flex_1()
                .min_h(px(0.0))
                .overflow_hidden()
                .p(px(16.0))
                .children(self.stats_view.as_ref().map(|(view, _)| view.clone()))
                .into_any_element(),
            DetailTab::Insights => div()
                .id("players-detail-pane")
                .test_support()
                .v_flex()
                .flex_1()
                .min_h(px(0.0))
                .overflow_hidden()
                .p(px(16.0))
                .children(self.insights_view.as_ref().map(|(view, _)| view.clone()))
                .into_any_element(),
        };

        div()
            .v_flex()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .min_h(px(0.0))
            .child(sticky_header)
            .when_some(banners, |this, el| this.child(el))
            .child(tab_body)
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
                                row.child(fact("manualRating", profile_pr(locale, pr)))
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
        if self.details.is_some() && self.restore_offset.is_some() {
            let ready = match self.detail_tab {
                DetailTab::Profile => !self.matches_loading,
                DetailTab::Stats => self
                    .stats_view
                    .as_ref()
                    .is_some_and(|(v, _)| v.read(cx).exportable().is_some()),
                DetailTab::Insights => self
                    .insights_view
                    .as_ref()
                    .is_some_and(|(v, _)| v.read(cx).exportable().is_some()),
            };
            if ready && let Some(offset) = self.restore_offset.take() {
                self.detail_scroll.set_offset(offset);
            }
        }
        if let Some(match_ids) = self.pending_bulk_analysis.take() {
            let parent = cx.entity().clone();
            window.defer(cx, move |window, cx| {
                open_bulk_analysis_dialog(match_ids, parent, window, cx);
            });
        }

        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);

        div()
            .id("players-workspace")
            .test_support()
            .key_context(CTX_PLAYERS)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|ws, _: &PlayersTabProfile, _, cx| {
                ws.set_detail_tab(DetailTab::Profile, cx);
            }))
            .on_action(cx.listener(|ws, _: &PlayersTabStats, _, cx| {
                ws.set_detail_tab(DetailTab::Stats, cx);
            }))
            .on_action(cx.listener(|ws, _: &PlayersTabInsights, _, cx| {
                ws.set_detail_tab(DetailTab::Insights, cx);
            }))
            .on_action(cx.listener(|ws, _: &PlayersNavigateBack, window, cx| {
                ws.navigate_back(window, cx);
            }))
            .on_action(cx.listener(|ws, _: &PlayersNavigateForward, window, cx| {
                ws.navigate_forward(window, cx);
            }))
            .on_action(cx.listener(|ws, _: &PlayersRefresh, _, cx| {
                ws.mark_dirty_or_refresh(cx);
            }))
            .on_mouse_move(cx.listener(|ws, ev: &MouseMoveEvent, _, cx| {
                if ws.dragging_splitter {
                    let delta = f32::from(ev.position.x) - ws.drag_start_x;
                    ws.set_sidebar_width(ws.drag_start_width + delta, false, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|ws, _: &MouseUpEvent, _, cx| {
                    if ws.dragging_splitter {
                        ws.dragging_splitter = false;
                        ws.persist_players_prefs(cx);
                        cx.notify();
                    }
                }),
            )
            .v_flex()
            .size_full()
            .min_h(px(0.0))
            .bg(p.bg)
            .text_color(p.text)
            .when_some(
                self.render_virtual_strip(p, locale, window, cx),
                |this, strip| this.child(strip),
            )
            .child(
                div()
                    .h_flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(self.render_master_list(p, locale, window, cx))
                    .child(self.render_sidebar_splitter(p, locale, cx))
                    .child(self.render_detail_pane(p, locale, window, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configure_app;
    use crate::local_state::{LocalUiState, PlayersUiPrefs};
    use chrono::NaiveDate;
    use gpui_kit::{
        WindowOptions,
        component::WindowExt,
        test::{TestQueryExt, TestWindowExt},
    };
    use neondojo::player_directory::{PlayerAlias, PlayerProfile, PlayerRating, PlayerRatingPoint};
    use neondojo::player_insights::MatchFormatFilter;
    use std::sync::{Arc, Mutex};

    fn make_real_details(id: Uuid, name: &str) -> PlayerDetails {
        PlayerDetails {
            profile: PlayerProfile {
                id,
                display_name: name.into(),
                first_name: name.into(),
                last_name: String::new(),
                match_count: 5,
                game_count: 25,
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
            rateable_match_count: 5,
        }
    }

    #[test]
    fn merge_preview_distinguishes_manual_ratings_with_the_same_rounded_value() {
        let profile = |pr| neondojo::player_directory::MergeProfile {
            profile: make_real_details(Uuid::new_v4(), "Alpha").profile,
            birth_year: None,
            profile_pr: pr,
            comment: String::new(),
            tags: vec![],
            aliases: vec![],
        };
        let rating = |pr, locale| directory::fields(&profile(pr), locale)[3].clone();
        assert_eq!(rating(Some(4.21), Locale::De), "4,21");
        assert_eq!(rating(Some(4.24), Locale::De), "4,24");
        assert_eq!(rating(Some(4.21), Locale::En), "4.21");
        assert!(rating(None, Locale::En).is_empty());
    }

    #[gpui_kit::test]
    fn initial_player_selection_survives_either_directory_load_order(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (_window, workspace) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| PlayersWorkspace::new(window, cx))
            })
            .unwrap()
        });
        workspace.update(cx, |ws, cx| {
            let first = Uuid::new_v4();
            ws.players = vec![PlayerSearchHit {
                profile: make_real_details(first, "Alpha").profile,
                matching_alias: None,
                name_platforms: Vec::new(),
            }];
            for virtuals_first in [true, false] {
                ws.selection = None;
                ws.players_loading = virtuals_first;
                ws.virtuals_loading = !virtuals_first;
                ws.select_initial_if_ready(cx);
                assert_eq!(ws.current_selection(), None);
                ws.players_loading = false;
                ws.virtuals_loading = false;
                ws.select_initial_if_ready(cx);
                assert_eq!(ws.current_selection(), Some(PlayerSelection::Real(first)));
            }
            let chosen = PlayerSelection::Real(Uuid::new_v4());
            ws.select_entry(chosen, cx);
            ws.select_initial_if_ready(cx);
            assert_eq!(ws.current_selection(), Some(chosen));
        });
    }

    #[test]
    fn match_details_do_not_reuse_the_actions_width() {
        let keys = |len| {
            (0..len)
                .map(|i| match_column_key(i, len))
                .collect::<Vec<_>>()
        };
        assert_eq!(keys(6), [0, 1, 2, 3, 4, 5]);
        assert_eq!(keys(10), [0, 1, 2, 3, 4, 6, 7, 8, 9, 5]);
    }

    #[gpui_kit::test]
    fn comparison_group_controls_scope_the_match_list(cx: &mut gpui_kit::TestAppContext) {
        let (window, workspace) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| PlayersWorkspace::new(window, cx))
            })
            .unwrap()
        });
        let id = Uuid::new_v4();
        let selection = PlayerSelection::Real(id);
        let shared = Uuid::new_v4();
        let mut details = make_real_details(id, "Alice");
        for name in ["XG-style PR v1 · Profile A", "XG-style PR v1 · Profile B"] {
            details.ratings.push(PlayerRating {
                profile: name.to_owned(),
                decisions: 10,
                value: 0.,
                checker_value: None,
                cube_value: None,
                match_count: 1,
            });
            details.rating_history.push(PlayerRatingPoint {
                contribution: Default::default(),
                match_id: shared,
                date: NaiveDate::from_ymd_opt(2026, 2, 1).unwrap().into(),
                profile: name.to_owned(),
                value: 0.,
                decisions: 10,
                checker_value: None,
                cube_value: None,
            });
        }
        workspace.update(cx, |ws, cx| {
            ws.on_player_updated(details, cx);
            ws.matches_page = 3;
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let query = |cx: &App| workspace.read(cx).match_query(selection, cx);
            assert!(query(cx).comparison_match_ids.is_none());
            window.within("player-pr-group").click(1usize, cx);
            window.render_frame(cx);
            assert_eq!(query(cx).comparison_match_ids, Some(vec![shared]));
            assert_eq!(query(cx).page, Some(1));
            window.click("player-pr-common", cx);
            window.render_frame(cx);
            // This isolated window has no backend. Never leave the old totals
            // in the table while waiting for a common decision comparison.
            assert!(workspace.read(cx).shared_ratings.ratings.is_empty());
            window.click("player-pr-common", cx);
            window.render_frame(cx);
            assert_eq!(query(cx).comparison_match_ids, Some(vec![shared]));
            assert_eq!(workspace.read(cx).shared_ratings.ratings.len(), 2);
            window.click("player-pr-include-0", cx);
            window.render_frame(cx);
            assert_eq!(query(cx).comparison_match_ids, Some(vec![]));
            window.click("player-pr-include-0", cx);
            window.render_frame(cx);
            assert_eq!(query(cx).comparison_match_ids, Some(vec![shared]));
            window.within("player-pr-group").click(0usize, cx);
            window.render_frame(cx);
            assert!(query(cx).comparison_match_ids.is_none());
        })
        .unwrap();
    }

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
            ws.details = Some(SelectedDetails::Real(make_real_details(id, "Alice")));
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
                decisions: 20,
                profile: "gnubg-2ply".into(),
                value: 4.25,
                checker_value: Some(3.7),
                cube_value: Some(5.5),
                match_count: 3,
            }],
            rating_history: vec![
                PlayerRatingPoint {
                    contribution: Default::default(),
                    match_id: Uuid::new_v4(),
                    date: NaiveDate::from_ymd_opt(2026, 2, 1).unwrap().into(),
                    profile: "gnubg-2ply".into(),
                    value: 5.0,
                    decisions: 100,
                    checker_value: Some(4.4),
                    cube_value: Some(6.2),
                },
                PlayerRatingPoint {
                    contribution: Default::default(),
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
            // Virtual strip is hidden when no virtual profiles exist; sidebar "+ New virtual" button is visible.
            assert!(window.try_find("virtual-player-strip").is_none());
            assert!(window.find("players-sidebar-new-virtual").visible());

            workspace.update(cx, |ws, cx| {
                ws.databases = vec![crate::workspaces::scope_picker::test_database("League")];
                ws.on_player_updated(sample_details, cx);
                assert_eq!(ws.current_selection(), Some(PlayerSelection::Real(pid)));
                assert!(ws.stats_view.is_none());
            });
            window.render_frame(cx);
            window.click("players-favorite", cx);
            window.render_frame(cx);
            assert_eq!(
                cx.global::<LocalUiState>().player_directory.favorites,
                vec![pid]
            );
            window.click("players-compact", cx);
            window.render_frame(cx);
            assert!(cx.global::<LocalUiState>().player_directory.compact);
            window.click("players-favorite", cx);
            window.render_frame(cx);
            assert!(
                cx.global::<LocalUiState>()
                    .player_directory
                    .favorites
                    .is_empty()
            );
            // Sticky header & Profile-only identity card are visible.
            assert!(window.find("players-sticky-header").visible());
            assert!(window.find("player-profile-identity-card").visible());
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
            workspace.update(cx, |ws, cx| {
                ws.profile_targets = Some(vec![m1, m2]);
                ws.start_analyze_unrated(cx);
                assert_eq!(ws.pending_bulk_analysis.take(), Some(vec![m1, m2]));
                ws.profile_targets = None;
            });

            // Switching to Stats keeps sticky header and hides Profile identity card.
            assert!(window.find("player-detail-tab-profile").visible());
            window.click("player-detail-tab-stats", cx);
            window.render_frame(cx);
            assert_eq!(workspace.read(cx).detail_tab, DetailTab::Stats);
            assert!(window.find("players-sticky-header").visible());
            assert!(window.try_find("player-profile-identity-card").is_none());
            // With no facade in this test, history alone must not leak into an unscoped chart.
            assert!(window.try_find("player-stats-trend").is_none());
            assert!(window.find("player-stats").visible());

            window.click("player-detail-tab-insights", cx);
            window.render_frame(cx);
            assert!(window.find("players-sticky-header").visible());
            assert!(window.try_find("player-profile-identity-card").is_none());
            assert!(window.find("player-insights").visible());
            assert!(workspace.read(cx).stats_view.is_some());

            // Filter change keeps BOTH sibling views alive in place.
            workspace.update(cx, |ws, cx| {
                ws.on_detail_event(
                    &PlayerDetailEvent::FilterChanged(StatsFilter {
                        format: MatchFormatFilter::Money,
                        ..StatsFilter::default()
                    }),
                    cx,
                );
            });
            assert!(workspace.read(cx).stats_view.is_some());
            assert!(workspace.read(cx).insights_view.is_some());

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

        let mut matches = (1..=13)
            .rev()
            .map(|index| DatabaseMatch {
                source_revision: 0,
                analysis_id: None,
                analysis_revision: None,
                review_state: Default::default(),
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
                white_player_id: None,
                black_player_id: Some(Uuid::from_u128(index)),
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
                white_net_luck: None,
                black_net_luck: None,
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
        let sample = &mut matches[0];
        let delta = |m: &DatabaseMatch| export::difference(m, &resolve_match_perspective(m));
        assert_eq!(delta(sample), None);
        sample.pr_profile = Some("gnubg-2ply".into());
        assert!((delta(sample).unwrap() + 1.5).abs() < 1e-10);
        sample.player_sides = Some(vec![1]);
        assert!((delta(sample).unwrap() - 1.5).abs() < 1e-10);
        sample.black_pr_override = Some(5.4);
        assert_eq!(delta(sample), None);
        sample.black_pr_override = None;
        sample.player_sides = Some(vec![0, 1]);
        assert_eq!(delta(sample), None);
        sample.player_sides = Some(vec![0]);
        sample.pr_profile = None;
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
            assert!(window.find("virtual-player-strip").visible());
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

    #[gpui_kit::test]
    fn initial_selection_handles_both_reply_orders_and_search_keys(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (window, workspace) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| PlayersWorkspace::new(window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            let first = Uuid::new_v4();
            let second = Uuid::new_v4();
            workspace.update(cx, |ws, cx| {
                for players_first in [true, false] {
                    ws.selection = None;
                    ws.virtuals_loading = players_first;
                    ws.players.clear();
                    let hit = PlayerSearchHit {
                        profile: make_real_details(first, "First").profile,
                        matching_alias: None,
                        name_platforms: vec![],
                    };
                    if players_first {
                        ws.players.push(hit.clone());
                    }
                    ws.select_initial_if_ready(cx);
                    assert_eq!(ws.selection, None);
                    ws.virtuals_loading = false;
                    ws.players = vec![hit];
                    ws.select_initial_if_ready(cx);
                    assert_eq!(ws.selection, Some(PlayerSelection::Real(first)));
                }
            });
            for key in ["down", "enter"] {
                workspace.update(cx, |ws, cx| {
                    ws.select_entry(PlayerSelection::Real(second), cx);
                    ws.focus_search(window, cx);
                });
                window.render_frame(cx);
                window.press(key, cx);
                window.render_frame(cx);
                assert_eq!(
                    workspace.read(cx).selection,
                    Some(PlayerSelection::Real(first))
                );
            }
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn players_history_prefs_and_down_key_selection_work(cx: &mut gpui_kit::TestAppContext) {
        let initial_state = LocalUiState {
            players: PlayersUiPrefs {
                detail_tab: "stats".into(),
                sidebar_width: Some(310.0),
                format_filter: "match".into(),
                independent_only: true,
                ..PlayersUiPrefs::default()
            },
            ..LocalUiState::default()
        };

        let (window, workspace) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(initial_state, false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| PlayersWorkspace::new(window, cx))
            })
            .unwrap()
        });

        let vp_id = Uuid::new_v4();
        let p1 = Uuid::new_v4();
        let p2 = Uuid::new_v4();

        cx.update_window(window, |_, window, cx| {
            // Prefs restored on mount.
            {
                let ws = workspace.read(cx);
                assert_eq!(ws.detail_tab, DetailTab::Stats);
                assert_eq!(ws.sidebar_width, 310.0);
                assert_eq!(ws.insight_filter.format, MatchFormatFilter::MatchPlay);
                assert!(ws.insight_filter.independent_only);
            }

            // Populate two real players and select a virtual profile first.
            workspace.update(cx, |ws, cx| {
                ws.players = vec![
                    PlayerSearchHit {
                        profile: make_real_details(p1, "Alpha").profile,
                        matching_alias: None,
                        name_platforms: Vec::new(),
                    },
                    PlayerSearchHit {
                        profile: make_real_details(p2, "Beta").profile,
                        matching_alias: None,
                        name_platforms: Vec::new(),
                    },
                ];
                ws.select_entry(PlayerSelection::Virtual(vp_id), cx);
                ws.list_focus.focus(window, cx);
                cx.notify();
            });
            window.render_frame(cx);

            // Pressing Down when a virtual profile is selected MUST select players[0] (Alpha), not Beta!
            window.press("down", cx);
            window.render_frame(cx);
            assert_eq!(
                workspace.read(cx).current_selection(),
                Some(PlayerSelection::Real(p1))
            );
            assert!(workspace.read(cx).can_go_back());
            assert!(!workspace.read(cx).can_go_forward());

            let database_id = Uuid::new_v4();
            workspace.update(cx, |ws, cx| {
                ws.set_detail_tab(DetailTab::Profile, cx);
                ws.selected_database_id = Some(database_id);
                ws.matches_page_size = 50;
                ws.matches_page = 3;
                ws.insight_filter.last_n_matches = Some(25);
                ws.insight_filter.opponent = Some(p2);
                ws.insight_filter.added_after = Some(123);
                ws.select_entry(PlayerSelection::Real(p1), cx);
                assert_eq!(ws.matches_page, 3);
                assert_eq!(ws.selected_database_id, Some(database_id));
            });
            // Pressing Down again moves to players[1] (Beta).
            window.press("down", cx);
            window.render_frame(cx);
            assert_eq!(
                workspace.read(cx).current_selection(),
                Some(PlayerSelection::Real(p2))
            );

            // Player-specific filters must stay with Alpha, even on a delayed switch.
            assert_eq!(workspace.read(cx).insight_filter.opponent, None);
            assert_eq!(workspace.read(cx).insight_filter.added_after, None);

            // Back -> Alpha -> Back -> Virtual -> Forward -> Alpha.
            workspace.update(cx, |ws, cx| ws.navigate_back(window, cx));
            assert_eq!(
                workspace.read(cx).current_selection(),
                Some(PlayerSelection::Real(p1))
            );
            assert!(workspace.read(cx).can_go_forward());
            assert_eq!(workspace.read(cx).matches_page, 3);
            assert_eq!(workspace.read(cx).insight_filter.opponent, Some(p2));
            assert_eq!(workspace.read(cx).insight_filter.added_after, Some(123));
            assert_eq!(workspace.read(cx).selected_database_id, Some(database_id));
            assert_eq!(workspace.read(cx).detail_tab, DetailTab::Profile);

            workspace.update(cx, |ws, cx| ws.navigate_back(window, cx));
            assert_eq!(
                workspace.read(cx).current_selection(),
                Some(PlayerSelection::Virtual(vp_id))
            );
            assert!(!workspace.read(cx).can_go_back());
            assert_eq!(workspace.read(cx).detail_tab, DetailTab::Stats);
            assert!(workspace.read(cx).matches_dirty);
            assert_eq!(workspace.read(cx).insight_filter.last_n_matches, None);

            workspace.update(cx, |ws, cx| {
                ws.detail_scroll
                    .set_offset(gpui_kit::point(px(0.), px(-120.)));
                ws.matches_page_size = 100;
                ws.navigate_forward(window, cx);
                assert_eq!(ws.matches_page, 2);
            });
            assert_eq!(
                workspace.read(cx).current_selection(),
                Some(PlayerSelection::Real(p1))
            );

            assert_eq!(workspace.read(cx).insight_filter.last_n_matches, Some(25));
            assert_eq!(workspace.read(cx).insight_filter.opponent, Some(p2));
            assert_eq!(workspace.read(cx).insight_filter.added_after, Some(123));

            workspace.update(cx, |ws, cx| {
                ws.navigate_back(window, cx);
                assert_eq!(ws.restore_offset.unwrap().y, px(-120.));
                ws.navigate_forward(window, cx);
            });

            // Changing detail tab & sidebar width persists to LocalUiState.
            workspace.update(cx, |ws, cx| {
                ws.set_detail_tab(DetailTab::Insights, cx);
                ws.set_sidebar_width(290.0, true, cx);
            });
            let persisted = cx.global::<LocalUiState>().players.clone();
            assert_eq!(persisted.detail_tab, "insights");
            assert_eq!(persisted.sidebar_width, Some(290.0));
        })
        .unwrap();
    }
}
