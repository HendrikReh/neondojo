//! Complete native GPUI Match Library workspace.
//!
//! Includes:
//! - [`sidebar`]: Database sidebar (`All databases`, user DBs, 4 protected system DBs, CRUD / Empty)
//! - [`search_panels`]: 4 mutually-exclusive accordion search panels (Filters + `AppliedFilterChips`,
//!   Notes search, Position ID search, cursor-paged Duplicate Match Finder)
//! - [`table`]: Dense Library table (15 toggleable / reorderable / resizable columns persisted in
//!   `LocalUiState::library` + 3 dynamic Position-ID occurrence columns, PR warnings, hidden-sort badge,
//!   numbered pagination, paused/unfinished-Competition routing to Play)
//! - [`dialogs`]: Database CRUD, match metadata editor, batch Copy/Move/Tags/Delete, and
//!   Bulk Match Analysis dialogs
//! - [`import_panel`]: Native macOS file & recursive folder pickers, Finder `MatchDropZone`,
//!   cooperative cancel, and `ImportWarningList`

mod details;
mod dialogs;
mod import_panel;
mod inspector;
mod job_watch;
mod match_edit;
mod match_grid;
mod search_panels;
mod sidebar;
pub mod state;
mod study;
mod table;

#[cfg(test)]
mod tests;

use crate::app_context::DesktopAppContext;
use crate::events::{ChangedMatches, WorkspaceEvent};
use crate::i18n::{
    current_locale, format_domain_error, format_facade_reply, format_facade_task_result,
    format_task_interruption, localized_input, task_interrupted_message,
};
use crate::keybindings::{
    CTX_LIBRARY, SplitterGrow, SplitterGrowFast, SplitterMax, SplitterMin, SplitterReset,
    SplitterShrink, SplitterShrinkFast,
};
use crate::local_state::LocalUiState;
use crate::theme::NeonTheme;
use crate::tokio_bridge::{ReadTask, TokioBridge};
use crate::ui::drop_zone::{DroppedMatchBatch, collect_match_files_in_background};
use crate::ui::pagination::{save_page_size, saved_page_size};
use crate::ui::splitter::vertical_splitter;
use crate::workspaces::players::summary::PlayerSelection;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, ListAlignment, ListState, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, PathPromptOptions, Render, SharedString, Styled, Subscription,
    TestSupportExt, Window,
    base::StyledExt,
    component::{
        input::{InputEvent, InputState},
        table::TableState,
    },
    div, px,
};
use neondojo::annotations::{AnnotationHit, AnnotationKind, AnnotationTagStyle};
use neondojo::databases::{ActionResponse, Database, DatabaseMatch, SavedLibraryFilter};
use neondojo::duplicate_matches::DuplicateMatchQuery;
use neondojo::facade::BackendFacade;
use neondojo::model::Job;
use neondojo_i18n::{I18n, Locale};
use state::{
    BulkAnalysisTracker, ColumnLayoutState, DUPLICATES_PAGE_SIZE, DuplicateFinderState,
    ImportFileRow, ImportFileStatus, ImportRunState, LibraryFilterState, LibrarySelectionState,
    NotesSearchState, OccurrenceColumn, SearchPanelKind, SortDirection, accepts_library_matches,
    can_analyze_match, clone_database_match, database_display_name, is_valid_position_id,
    row_open_event, toggle_search_panel,
};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, atomic::Ordering};
use uuid::Uuid;

const SIDEBAR_DEFAULT_WIDTH: f32 = 236.0;
const SIDEBAR_MIN_WIDTH: f32 = 200.0;
const SIDEBAR_MAX_WIDTH: f32 = 360.0;
const INSPECTOR_DEFAULT_WIDTH: f32 = 300.0;
const INSPECTOR_MIN_WIDTH: f32 = 240.0;
const INSPECTOR_MAX_WIDTH: f32 = 480.0;
const SPLITTER_WIDTH: f32 = 8.0;
const SPLITTER_STEP: f32 = 16.0;
const SPLITTER_STEP_FAST: f32 = 48.0;

pub(super) enum BatchResult {
    Actions(state::BatchActionSummary),
    Export(PathBuf),
}

/// Persistent `InputState` entities backing the search bar, filters, notes, and position search.
pub(super) struct LibraryInputs {
    pub q: Entity<InputState>,
    pub player: Entity<InputState>,
    pub match_name: Entity<InputState>,
    pub tournament: Entity<InputState>,
    pub round: Entity<InputState>,
    pub place: Entity<InputState>,
    pub date_from: Entity<InputState>,
    pub date_to: Entity<InputState>,
    pub tag: Entity<InputState>,
    pub comment: Entity<InputState>,
    pub match_points_min: Entity<InputState>,
    pub match_points_max: Entity<InputState>,
    pub pr_min: Entity<InputState>,
    pub pr_max: Entity<InputState>,
    pub position_id: Entity<InputState>,
    pub notes_query: Entity<InputState>,
    pub notes_tag: Entity<InputState>,
}

/// Complete native GPUI Match Library workspace entity.
pub struct LibraryWorkspace {
    pub(super) visible: bool,
    pub(super) facade: Option<BackendFacade>,
    focus_handle: FocusHandle,

    // Database sidebar, smart collections & table data
    pub(super) databases: Rc<Vec<Database>>,
    pub(super) saved_filters: Rc<Vec<SavedLibraryFilter>>,
    pub(super) active_saved_filter_id: Option<Uuid>,
    my_profile: Option<Uuid>,
    my_profile_name: Option<String>,
    show_selection: bool,
    comparison: details::Comparison,
    deck_name: Entity<InputState>,
    deck_busy: bool,
    action_notice: Option<String>,
    insights: Option<Result<neondojo::databases::LibraryInsights, String>>,
    insights_task: Option<gpui_kit::Task<()>>,
    preparation_epoch: u64,
    bulk_preparation: Option<ReadTask<()>>,
    preparation_progress: Option<(usize, usize)>,
    pub(super) selected_database_id: Option<Uuid>,
    pub(super) import_database_id: Option<Uuid>,
    pub(super) matches: Rc<[DatabaseMatch]>,
    pub(super) tag_styles: Rc<[AnnotationTagStyle]>,
    pub(super) total_matches: Option<i64>,
    pub(super) page: usize,
    pub(super) page_size: usize,
    pub(super) sort: String,
    pub(super) direction: SortDirection,
    pub(super) loading_matches: bool,
    pub(super) load_error: Option<SharedString>,
    pub(super) focused_row: Option<usize>,
    pub(super) selection_anchor: Option<usize>,

    match_table: Entity<TableState<match_grid::MatchGrid>>,
    match_table_host: Entity<match_grid::MatchTableHost>,

    // Resizable sidebar & Match Quick Inspector state
    center_width: u32,
    expand_columns: bool,
    sidebar_collapsed: bool,
    layout: String,
    emphasize_pr: u8,
    luck_bars: bool,
    pub(super) sidebar_width: f32,
    sidebar_splitter_focus: FocusHandle,
    sidebar_dragging: bool,
    sidebar_drag_start_x: f32,
    sidebar_drag_start_width: f32,
    sidebar_drag_saved_width: f32,

    pub(super) inspector_open: bool,
    pub(super) inspector_width: f32,
    inspector_splitter_focus: FocusHandle,
    inspector_dragging: bool,
    inspector_drag_start_x: f32,
    inspector_drag_start_width: f32,
    inspector_drag_saved_width: f32,
    pub(super) inspector_match_id: Option<Uuid>,
    pub(super) inspector_loading: bool,
    details: Rc<details::Details>,
    detail_cache: std::collections::VecDeque<(details::Key, Rc<details::Details>)>,
    inspector_epoch: u64,
    _inspector_task: Option<ReadTask<()>>,

    // Column preferences, picker & bulk queue popovers
    pub(super) columns: ColumnLayoutState,
    pub(super) show_column_picker: bool,
    pub(super) show_bulk_queue_popover: bool,

    // Search panels (mutually exclusive accordion) + separated draft vs applied filters
    pub(super) active_search_panel: Option<SearchPanelKind>,
    pub(super) draft_filters: LibraryFilterState,
    pub(super) applied_filters: LibraryFilterState,
    pub(super) position_draft: String,
    pub(super) position_error: Option<SharedString>,
    pub(super) notes_search: NotesSearchState,
    pub(super) duplicates: DuplicateFinderState,
    pub(super) inputs: LibraryInputs,

    // Cross-page selection & batch notices
    pub(super) selection: LibrarySelectionState,
    pub(super) last_batch_banner: Option<BatchResult>,

    // Live bulk analysis tracker
    pub(super) bulk_tracker: BulkAnalysisTracker,

    // Native import & Finder drop zone
    pub(super) show_drop_zone: bool,
    pub(super) import_run: Option<ImportRunState>,
    import_result_list: ListState,

    // Deferred window-scoped actions requested from window-less public hooks
    pending_position_input_sync: Option<String>,
    pending_bulk_analysis_ids: Option<Vec<Uuid>>,

    // Monotonic epoch counters & abortable read tasks
    db_epoch: u64,
    saved_filters_epoch: u64,
    matches_epoch: u64,
    pending_job_refresh: bool,
    dirty_while_hidden: bool,
    notes_epoch: u64,
    duplicates_epoch: u64,
    _databases_task: Option<ReadTask<()>>,
    _saved_filters_task: Option<ReadTask<()>>,
    _matches_task: Option<ReadTask<()>>,
    _notes_task: Option<ReadTask<()>>,
    _duplicates_task: Option<ReadTask<()>>,
    restore_watch: Option<gpui_kit::Task<()>>,
    job_watch: Option<job_watch::LibraryJobWatch>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<WorkspaceEvent> for LibraryWorkspace {}

impl LibraryWorkspace {
    /// Creates a new [`LibraryWorkspace`], restoring persisted column & database
    /// preferences from [`LocalUiState`] and initiating the initial backend load when connected.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let local_state = cx.try_global::<LocalUiState>().cloned().unwrap_or_default();
        let facade = cx
            .try_global::<DesktopAppContext>()
            .and_then(DesktopAppContext::facade);

        let selected_database_id = Uuid::parse_str(local_state.library.database_id.trim()).ok();
        let columns = ColumnLayoutState::from_prefs(&local_state.library);
        let bulk_tracker = BulkAnalysisTracker::from_prefs(&local_state.library);
        let sidebar_width = local_state
            .library
            .sidebar_width
            .map(|w| (w as f32).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH))
            .unwrap_or(SIDEBAR_DEFAULT_WIDTH);
        let inspector_open = local_state.library.inspector_open;
        let inspector_width = local_state
            .library
            .inspector_width
            .map(|w| (w as f32).clamp(INSPECTOR_MIN_WIDTH, INSPECTOR_MAX_WIDTH))
            .unwrap_or(INSPECTOR_DEFAULT_WIDTH);

        let inputs = LibraryInputs {
            q: localized_input("app", "app.searchPlaceholder", window, cx),
            player: cx.new(|cx| InputState::new(window, cx)),
            match_name: cx.new(|cx| InputState::new(window, cx)),
            tournament: cx.new(|cx| InputState::new(window, cx)),
            round: cx.new(|cx| InputState::new(window, cx)),
            place: cx.new(|cx| InputState::new(window, cx)),
            date_from: localized_input("library", "datePlaceholder", window, cx),
            date_to: localized_input("library", "datePlaceholder", window, cx),
            tag: cx.new(|cx| InputState::new(window, cx)),
            comment: cx.new(|cx| InputState::new(window, cx)),
            match_points_min: cx.new(|cx| InputState::new(window, cx)),
            match_points_max: cx.new(|cx| InputState::new(window, cx)),
            pr_min: cx.new(|cx| InputState::new(window, cx)),
            pr_max: cx.new(|cx| InputState::new(window, cx)),
            position_id: localized_input("app", "app.positionPlaceholder", window, cx),
            notes_query: localized_input("annotation", "queryPlaceholder", window, cx),
            notes_tag: localized_input("annotation", "tagPlaceholder", window, cx),
        };

        let match_table = match_grid::MatchGrid::new_table(window, cx);
        let match_table_host =
            cx.new(|cx| match_grid::MatchTableHost::new(match_table.clone(), cx));
        let mut subscriptions = vec![
            cx.subscribe(&match_table, Self::on_match_table_event),
            cx.observe_global::<crate::app_context::RatingPreference>(
                Self::refresh_on_library_mutated,
            ),
            cx.observe_global::<crate::i18n::LocaleGlobal>(|this, cx| {
                this.sync_match_table(current_locale(cx), cx);
            }),
        ];
        Self::subscribe_filter_input(
            &mut subscriptions,
            &inputs.q,
            window,
            cx,
            |this, val| this.draft_filters.q = val,
            true,
        );
        Self::subscribe_filter_input(
            &mut subscriptions,
            &inputs.player,
            window,
            cx,
            |this, val| this.draft_filters.player = val,
            true,
        );
        Self::subscribe_filter_input(
            &mut subscriptions,
            &inputs.match_name,
            window,
            cx,
            |this, val| this.draft_filters.match_name = val,
            true,
        );
        Self::subscribe_filter_input(
            &mut subscriptions,
            &inputs.tournament,
            window,
            cx,
            |this, val| this.draft_filters.tournament = val,
            true,
        );
        Self::subscribe_filter_input(
            &mut subscriptions,
            &inputs.place,
            window,
            cx,
            |this, val| this.draft_filters.place = val,
            true,
        );
        Self::subscribe_filter_input(
            &mut subscriptions,
            &inputs.round,
            window,
            cx,
            |this, val| this.draft_filters.round = val,
            true,
        );
        Self::subscribe_filter_input(
            &mut subscriptions,
            &inputs.date_from,
            window,
            cx,
            |this, val| this.draft_filters.date_from = val,
            true,
        );
        Self::subscribe_filter_input(
            &mut subscriptions,
            &inputs.date_to,
            window,
            cx,
            |this, val| this.draft_filters.date_to = val,
            true,
        );
        Self::subscribe_filter_input(
            &mut subscriptions,
            &inputs.tag,
            window,
            cx,
            |this, val| this.draft_filters.tag = val,
            true,
        );
        Self::subscribe_filter_input(
            &mut subscriptions,
            &inputs.comment,
            window,
            cx,
            |this, val| this.draft_filters.comment = val,
            true,
        );
        Self::subscribe_filter_input(
            &mut subscriptions,
            &inputs.match_points_min,
            window,
            cx,
            |this, val| this.draft_filters.match_points_min = val,
            true,
        );
        Self::subscribe_filter_input(
            &mut subscriptions,
            &inputs.match_points_max,
            window,
            cx,
            |this, val| this.draft_filters.match_points_max = val,
            true,
        );
        Self::subscribe_filter_input(
            &mut subscriptions,
            &inputs.pr_min,
            window,
            cx,
            |this, val| this.draft_filters.pr_min = val,
            true,
        );
        Self::subscribe_filter_input(
            &mut subscriptions,
            &inputs.pr_max,
            window,
            cx,
            |this, val| this.draft_filters.pr_max = val,
            true,
        );

        subscriptions.push(cx.subscribe_in(
            &inputs.position_id,
            window,
            |this, state, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    this.position_draft = state.read(cx).value().to_string();
                    this.position_error = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.submit_position_search_input(cx);
                }
                _ => {}
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &inputs.notes_query,
            window,
            |this, state, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    this.notes_search.query = state.read(cx).value().to_string();
                    this.notes_search.error = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.run_notes_search(1, cx);
                }
                _ => {}
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &inputs.notes_tag,
            window,
            |this, state, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    this.notes_search.exact_tag = state.read(cx).value().to_string();
                    this.notes_search.error = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.run_notes_search(1, cx);
                }
                _ => {}
            },
        ));

        let saved_sort = local_state
            .tables
            .get("library-matches")
            .and_then(|prefs| prefs.sort.as_ref());
        let mut workspace = Self {
            visible: true,
            facade,
            focus_handle: cx.focus_handle(),
            databases: Rc::default(),
            saved_filters: Rc::default(),
            active_saved_filter_id: None,
            my_profile: None,
            my_profile_name: None,
            show_selection: false,
            comparison: Default::default(),
            deck_name: localized_input("library", "deckName", window, cx),
            deck_busy: false,
            action_notice: None,
            insights: None,
            insights_task: None,
            preparation_epoch: 0,
            bulk_preparation: None,
            preparation_progress: None,
            selected_database_id,
            import_database_id: None,
            matches: Rc::default(),
            tag_styles: Rc::default(),
            total_matches: None,
            page: 1,
            page_size: saved_page_size("library-matches", cx),
            sort: saved_sort.map_or_else(|| "created_at".to_owned(), |sort| sort.column.clone()),
            direction: if saved_sort.is_some_and(|sort| !sort.descending) {
                SortDirection::Asc
            } else {
                SortDirection::Desc
            },
            loading_matches: false,
            load_error: None,
            focused_row: None,
            selection_anchor: None,
            center_width: 0,
            expand_columns: false,
            sidebar_collapsed: local_state.library.sidebar_collapsed,
            layout: local_state.library.layout.clone(),
            emphasize_pr: local_state.library.emphasize_pr,
            luck_bars: local_state.library.luck_bars,
            sidebar_width,
            sidebar_splitter_focus: cx.focus_handle(),
            sidebar_dragging: false,
            sidebar_drag_start_x: 0.0,
            sidebar_drag_start_width: sidebar_width,
            sidebar_drag_saved_width: sidebar_width,
            inspector_open,
            inspector_width,
            inspector_splitter_focus: cx.focus_handle(),
            inspector_dragging: false,
            inspector_drag_start_x: 0.0,
            inspector_drag_start_width: inspector_width,
            inspector_drag_saved_width: inspector_width,
            inspector_match_id: None,
            inspector_loading: false,
            details: Default::default(),
            detail_cache: Default::default(),
            inspector_epoch: 0,
            _inspector_task: None,
            columns,
            match_table,
            match_table_host,
            show_column_picker: false,
            show_bulk_queue_popover: false,
            active_search_panel: None,
            draft_filters: LibraryFilterState::default(),
            applied_filters: LibraryFilterState::default(),
            position_draft: String::new(),
            position_error: None,
            notes_search: NotesSearchState::new(),
            duplicates: DuplicateFinderState::default(),
            inputs,
            selection: LibrarySelectionState::default(),
            last_batch_banner: None,
            bulk_tracker,
            show_drop_zone: false,
            import_run: None,
            import_result_list: ListState::new(
                0,
                ListAlignment::Top,
                px(import_panel::RESULTS_MAX_HEIGHT),
            ),
            pending_position_input_sync: None,
            pending_bulk_analysis_ids: None,
            db_epoch: 0,
            saved_filters_epoch: 0,
            matches_epoch: 0,
            pending_job_refresh: false,
            dirty_while_hidden: false,
            notes_epoch: 0,
            duplicates_epoch: 0,
            _databases_task: None,
            _saved_filters_task: None,
            _matches_task: None,
            _notes_task: None,
            _duplicates_task: None,
            restore_watch: None,
            job_watch: None,
            _subscriptions: subscriptions,
        };

        workspace.sync_match_table(current_locale(cx), cx);

        if workspace.facade.is_some() {
            workspace.reload_all(cx);
            workspace.sync_job_watcher(cx);
        }

        workspace
    }

    fn subscribe_filter_input<F>(
        subs: &mut Vec<Subscription>,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
        mut setter: F,
        submit_on_enter: bool,
    ) where
        F: FnMut(&mut Self, String) + 'static,
    {
        subs.push(cx.subscribe_in(
            input,
            window,
            move |this, state, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    setter(this, state.read(cx).value().to_string());
                    cx.notify();
                }
                InputEvent::PressEnter { .. } if submit_on_enter => {
                    this.apply_current_filters(cx);
                }
                _ => {}
            },
        ));
    }

    // ── Required Public Cross-Workspace Hooks ────────────────────────────────

    pub fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }

    pub fn reset_pane_widths(&mut self, cx: &mut Context<Self>) {
        self.sidebar_width = SIDEBAR_DEFAULT_WIDTH;
        self.inspector_width = INSPECTOR_DEFAULT_WIDTH;
        self.persist_library_prefs(cx);
        cx.notify();
    }

    pub fn refresh_from_shortcut(&mut self, cx: &mut Context<Self>) {
        if self.facade.is_some() && !self.loading_matches {
            self.reload_all(cx);
        }
    }

    pub fn toggle_inspector(&mut self, cx: &mut Context<Self>) {
        self.set_inspector_open(!self.inspector_open, cx);
    }

    pub(super) fn set_inspector_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.inspector_open == open {
            return;
        }
        self.inspector_open = open;
        if !open {
            self.stop_inspector();
        }
        if open {
            if self.focused_row.is_none() && !self.matches.is_empty() {
                self.focused_row = Some(0);
                self.sync_match_rows(cx);
            }
            if let Some(m) = self.focused_match() {
                let id = m.id;
                self.load_inspector_details(id, cx);
            }
        }
        self.persist_library_prefs(cx);
        cx.notify();
    }

    pub fn select_current_page(&mut self, cx: &mut Context<Self>) {
        if self.matches.is_empty() {
            return;
        }
        self.selection.set_many(&self.matches, true);
        self.sync_match_rows(cx);
        cx.notify();
    }

    pub fn move_focus_row(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.matches.len();
        if len == 0 {
            return;
        }
        let next = match self.focused_row {
            None => {
                if delta >= 0 {
                    0
                } else {
                    len - 1
                }
            }
            Some(cur) => {
                let target = cur as isize + delta;
                target.clamp(0, (len - 1) as isize) as usize
            }
        };
        self.set_focused_row(Some(next), true, cx);
    }

    pub fn toggle_focused_row_selection(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.focused_row else {
            return;
        };
        let Some(item) = self.matches.get(ix).map(clone_database_match) else {
            return;
        };
        let next = !self.selection.contains(item.id);
        self.selection.set_many(&[item], next);
        self.selection_anchor = Some(ix);
        self.sync_match_rows(cx);
        cx.notify();
    }

    pub fn open_focused_row(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.focused_match().map(clone_database_match) else {
            return;
        };
        self.open_library_match(&item, cx);
    }

    pub fn handle_escape(&mut self, cx: &mut Context<Self>) {
        if self.show_bulk_queue_popover {
            self.show_bulk_queue_popover = false;
            cx.notify();
            return;
        }
        if self.show_column_picker {
            self.show_column_picker = false;
            cx.notify();
            return;
        }
        if self.active_search_panel.is_some() {
            self.active_search_panel = None;
            cx.notify();
            return;
        }
        if !self.selection.is_empty() {
            self.selection.clear();
            self.sync_match_rows(cx);
            cx.notify();
        }
    }

    pub(super) fn focused_match(&self) -> Option<&DatabaseMatch> {
        self.focused_row.and_then(|ix| self.matches.get(ix))
    }

    pub(super) fn set_focused_row(
        &mut self,
        row: Option<usize>,
        scroll: bool,
        cx: &mut Context<Self>,
    ) {
        let clamped = row.filter(|&ix| ix < self.matches.len());
        self.focused_row = clamped;
        if scroll && let Some(ix) = clamped {
            self.match_table
                .update(cx, |table, cx| table.scroll_to_row(ix, cx));
        }
        self.sync_match_rows(cx);
        if self.inspector_open {
            if let Some(m) = self.focused_match() {
                let id = m.id;
                if self.inspector_match_id != Some(id) {
                    self.load_inspector_details(id, cx);
                }
            } else {
                self.stop_inspector();
            }
        }
        cx.notify();
    }

    pub(super) fn select_range_to(&mut self, target_row: usize, cx: &mut Context<Self>) {
        let anchor = self.selection_anchor.unwrap_or(target_row);
        self.selection
            .select_range(&self.matches, anchor, target_row);
        self.set_focused_row(Some(target_row), false, cx);
    }

    pub(super) fn open_player_profile(
        &mut self,
        player_id: Option<Uuid>,
        name: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = player_id {
            cx.emit(WorkspaceEvent::OpenPlayer {
                selection: PlayerSelection::Real(id),
                tab: None,
            });
        } else if !name.trim().is_empty() {
            crate::events::open_player_by_name(name, None, false, cx);
        }
    }

    pub(super) fn has_unapplied_filter_drafts(&self) -> bool {
        self.draft_filters != self.applied_filters
    }

    /// Called by `AppShell` when the Match Library tab is shown or hidden.
    /// Pauses live job watchers while hidden and refreshes when shown again.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if !visible && let Some(run) = &mut self.import_run {
            run.open_single_match = false;
        }
        self.refresh_facade_from_global(cx);
        if visible {
            self.dirty_while_hidden = false;
            self.sync_match_table(current_locale(cx), cx);
            if self.facade.is_some() {
                self.reload_all(cx);
                self.sync_job_watcher(cx);
            }
        } else {
            self.stop_inspector();
            self.bulk_preparation = None;
            self.comparison.clear();
            self.preparation_progress = None;
            self.detail_cache.clear();
            self.restore_watch = None;
            self.job_watch = None;
        }
        cx.notify();
    }

    /// Focuses the primary match search input (`⌘F`).
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inputs
            .q
            .update(cx, |input, cx| input.focus(window, cx));
    }

    /// Applies an exact 14-character GNUbg Position ID search (for example triggered
    /// from Analysis via `WorkspaceEvent::SearchPositionInLibrary`).
    pub fn apply_position_search(&mut self, position_id: String, cx: &mut Context<Self>) {
        let trimmed = position_id.trim().to_string();
        self.active_search_panel = Some(SearchPanelKind::Position);
        self.position_draft = trimmed.clone();
        self.pending_position_input_sync = Some(trimmed.clone());

        if trimmed.is_empty() {
            self.position_error = None;
            self.draft_filters.position_id.clear();
            self.applied_filters.position_id.clear();
            self.page = 1;
            self.sync_match_table(current_locale(cx), cx);
            self.load_matches(cx);
            cx.notify();
            return;
        }

        if !is_valid_position_id(&trimmed) {
            let locale = current_locale(cx);
            self.position_error = Some(SharedString::from(I18n::t(
                locale,
                "library",
                "invalidPositionId",
            )));
            cx.notify();
            return;
        }

        self.position_error = None;
        self.draft_filters.position_id = trimmed.clone();
        self.applied_filters.position_id = trimmed;
        self.page = 1;
        self.sync_match_table(current_locale(cx), cx);
        self.load_matches(cx);
        cx.notify();
    }

    /// Queues a Bulk Match Analysis dialog for the supplied match IDs (for example
    /// triggered from Player Directory via `WorkspaceEvent::StartBulkAnalysis`).
    pub fn start_bulk_analysis(&mut self, match_ids: Vec<Uuid>, cx: &mut Context<Self>) {
        if match_ids.is_empty() {
            return;
        }
        self.refresh_facade_from_global(cx);
        let mut seen = std::collections::HashSet::new();
        self.bulk_preparation = None;
        self.preparation_progress = None;
        self.preparation_epoch = self.preparation_epoch.wrapping_add(1);
        self.pending_bulk_analysis_ids = Some(
            match_ids
                .into_iter()
                .filter(|id| seen.insert(*id))
                .collect(),
        );
        cx.notify();
    }

    /// Imports files and/or recursive folders (for example from Finder drop or menu actions).
    /// The folder walk runs on the background executor; the import starts once it finishes.
    pub fn import_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let walk = collect_match_files_in_background(paths, cx);
        cx.spawn(async move |this, cx| {
            let batch = walk.await;
            let _ = this.update(cx, |ws, cx| ws.start_import_batch(batch, cx));
        })
        .detach();
    }

    /// Refreshes databases, match table, and active duplicate results after an external mutation.
    /// When the workspace is hidden, records `dirty_while_hidden` and defers reloading until
    /// `set_visible(true)` so background progress ticks never trigger hidden DB queries.
    pub fn refresh_on_library_mutated(&mut self, cx: &mut Context<Self>) {
        if !self.visible {
            self.dirty_while_hidden = true;
            return;
        }
        self.dirty_while_hidden = false;
        self.refresh_facade_from_global(cx);
        self.sync_match_table(current_locale(cx), cx);
        if self.facade.is_some() {
            self.reload_all(cx);
            if self.active_search_panel == Some(SearchPanelKind::Duplicates)
                && self.duplicates.searched
            {
                self.load_duplicates(false, cx);
            }
        }
    }

    // ── Internal State & Navigation Helpers ──────────────────────────────────

    fn refresh_facade_from_global(&mut self, cx: &App) {
        if self.facade.is_none() {
            self.facade = cx
                .try_global::<DesktopAppContext>()
                .and_then(DesktopAppContext::facade);
        }
    }

    pub(super) fn effective_import_database_id(&self) -> Option<Uuid> {
        if let Some(id) = self.import_database_id
            && accepts_library_matches(id)
            && self.databases.iter().any(|d| d.id == id)
        {
            return Some(id);
        }
        if let Some(id) = self.selected_database_id
            && accepts_library_matches(id)
            && self.databases.iter().any(|d| d.id == id)
        {
            return Some(id);
        }
        self.databases
            .iter()
            .find(|d| d.is_default && accepts_library_matches(d.id))
            .or_else(|| {
                self.databases
                    .iter()
                    .find(|d| accepts_library_matches(d.id))
            })
            .map(|d| d.id)
    }

    fn switch_layout(&mut self, layout: &str, cx: &mut Context<Self>) {
        if self.layout == layout {
            return;
        }
        self.persist_library_prefs(cx);
        let saved = cx
            .try_global::<LocalUiState>()
            .and_then(|state| state.library.layouts.get(layout))
            .cloned();
        self.layout = layout.to_owned();
        if let Some(saved) = saved {
            self.columns = ColumnLayoutState::from_prefs(&crate::local_state::LibraryUiPrefs {
                visible_columns: saved.visible_columns,
                column_order: saved.column_order,
                column_widths: saved.column_widths,
                ..Default::default()
            });
            self.sort = saved.sort.column;
            self.direction = if saved.sort.descending {
                SortDirection::Desc
            } else {
                SortDirection::Asc
            };
        } else {
            self.columns = ColumnLayoutState::preset(layout);
            self.sort = "created_at".into();
            self.direction = SortDirection::Desc;
        }
        if !self.applied_filters.has_position_filter()
            && OccurrenceColumn::ALL
                .iter()
                .any(|c| c.sort_key() == self.sort)
        {
            self.sort = "created_at".into();
        }
        crate::ui::table::update_preferences("library-matches", cx, |prefs| {
            prefs.sort = Some(crate::local_state::TableSort::new(
                self.sort.clone(),
                self.direction == SortDirection::Desc,
            ));
        });
        self.page = 1;
        self.persist_library_prefs(cx);
        self.load_matches(cx);
        cx.notify();
    }

    pub(super) fn persist_library_prefs(&self, cx: &mut Context<Self>) {
        let mut state = cx.try_global::<LocalUiState>().cloned().unwrap_or_default();
        state.library.database_id = self
            .selected_database_id
            .map(|id| id.to_string())
            .unwrap_or_default();
        state.library.sidebar_width = Some(self.sidebar_width.round() as u32);
        state.library.inspector_open = self.inspector_open;
        state.library.inspector_width = Some(self.inspector_width.round() as u32);
        self.columns.write_to_prefs(&mut state.library);
        let prefs = &mut state.library;
        prefs.layout = self.layout.clone();
        prefs.sidebar_collapsed = self.sidebar_collapsed;
        prefs.luck_bars = self.luck_bars;
        prefs.emphasize_pr = self.emphasize_pr;
        prefs.layouts.insert(
            self.layout.clone(),
            crate::local_state::LibraryLayout {
                visible_columns: prefs.visible_columns.clone(),
                column_order: prefs.column_order.clone(),
                column_widths: prefs.column_widths.clone(),
                sort: crate::local_state::TableSort::new(
                    self.sort.clone(),
                    self.direction == SortDirection::Desc,
                ),
            },
        );
        self.sync_match_table(current_locale(cx), cx);
        self.bulk_tracker.write_to_prefs(&mut state.library);
        cx.set_global(state.clone());

        #[cfg(not(test))]
        {
            state.save_debounced(LocalUiState::default_path());
        }
    }

    pub(super) fn select_database(&mut self, db_id: Option<Uuid>, cx: &mut Context<Self>) {
        if self.selected_database_id == db_id && self.active_saved_filter_id.is_none() {
            return;
        }
        self.active_saved_filter_id = None;
        self.open_database(db_id, cx);
    }

    pub(crate) fn open_database(&mut self, db_id: Option<Uuid>, cx: &mut Context<Self>) {
        self.selected_database_id = db_id;
        self.page = 1;
        self.selection.clear();
        self.focused_row = None;
        self.selection_anchor = None;
        self.duplicates.clear();
        self.persist_library_prefs(cx);
        self.load_matches(cx);
        if self.active_search_panel == Some(SearchPanelKind::Duplicates) {
            self.load_duplicates(false, cx);
        }
        cx.notify();
    }

    pub(super) fn toggle_panel(&mut self, panel: SearchPanelKind, cx: &mut Context<Self>) {
        toggle_search_panel(&mut self.active_search_panel, panel);
        if self.active_search_panel == Some(SearchPanelKind::Duplicates)
            && !self.duplicates.searched
            && !self.duplicates.loading
            && self.facade.is_some()
        {
            self.load_duplicates(false, cx);
        }
        cx.notify();
    }

    pub(super) fn apply_current_filters(&mut self, cx: &mut Context<Self>) {
        if self.draft_filters.has_validation_errors() {
            cx.notify();
            return;
        }
        self.applied_filters = self.draft_filters.clone();
        self.reload_filter_results(cx);
    }

    fn set_profile_filter(
        &mut self,
        player: Option<Uuid>,
        profile: Option<Uuid>,
        cx: &mut Context<Self>,
    ) {
        self.applied_filters.set_scope(player, profile);
        self.draft_filters.set_scope(player, profile);
        self.reload_filter_results(cx);
    }

    fn reload_filter_results(&mut self, cx: &mut Context<Self>) {
        self.active_saved_filter_id = None;
        self.page = 1;
        self.sync_match_table(current_locale(cx), cx);
        self.load_matches(cx);
        cx.notify();
    }

    pub(super) fn submit_position_search_input(&mut self, cx: &mut Context<Self>) {
        let draft = self.position_draft.clone();
        self.apply_position_search(draft, cx);
    }

    pub(super) fn remove_filter_chip(
        &mut self,
        chip_id: &str,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let removed_applied = self.applied_filters.remove_filter(chip_id);
        let removed_draft = self.draft_filters.remove_filter(chip_id);
        if !removed_applied && !removed_draft {
            return;
        }
        self.active_saved_filter_id = None;
        if chip_id == "position_id" {
            self.position_draft.clear();
            self.position_error = None;
            if OccurrenceColumn::ALL
                .iter()
                .any(|c| c.sort_key() == self.sort)
            {
                self.sort = "created_at".to_string();
                self.direction = SortDirection::Desc;
            }
        }
        if let Some(window) = window {
            self.sync_filter_inputs_to_window(window, cx);
        } else if chip_id == "position_id" {
            self.pending_position_input_sync = Some(String::new());
        }
        self.page = 1;
        self.sync_match_table(current_locale(cx), cx);
        self.load_matches(cx);
        cx.notify();
    }

    pub(super) fn clear_all_filters(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.draft_filters.clear();
        self.applied_filters.clear();
        self.active_saved_filter_id = None;
        self.position_draft.clear();
        self.position_error = None;
        if OccurrenceColumn::ALL
            .iter()
            .any(|c| c.sort_key() == self.sort)
        {
            self.sort = "created_at".to_string();
            self.direction = SortDirection::Desc;
        }
        if let Some(window) = window {
            self.sync_filter_inputs_to_window(window, cx);
        } else {
            self.pending_position_input_sync = Some(String::new());
        }
        self.page = 1;
        self.sync_match_table(current_locale(cx), cx);
        self.load_matches(cx);
        cx.notify();
    }

    pub(super) fn sync_filter_inputs_to_window(&self, window: &mut Window, cx: &mut Context<Self>) {
        let pairs = [
            (&self.inputs.q, &self.draft_filters.q),
            (&self.inputs.player, &self.draft_filters.player),
            (&self.inputs.match_name, &self.draft_filters.match_name),
            (&self.inputs.tournament, &self.draft_filters.tournament),
            (&self.inputs.round, &self.draft_filters.round),
            (&self.inputs.place, &self.draft_filters.place),
            (&self.inputs.date_from, &self.draft_filters.date_from),
            (&self.inputs.date_to, &self.draft_filters.date_to),
            (&self.inputs.tag, &self.draft_filters.tag),
            (&self.inputs.comment, &self.draft_filters.comment),
            (
                &self.inputs.match_points_min,
                &self.draft_filters.match_points_min,
            ),
            (
                &self.inputs.match_points_max,
                &self.draft_filters.match_points_max,
            ),
            (&self.inputs.pr_min, &self.draft_filters.pr_min),
            (&self.inputs.pr_max, &self.draft_filters.pr_max),
            (&self.inputs.position_id, &self.position_draft),
        ];
        for (input, val) in pairs {
            let owned = val.to_string();
            input.update(cx, |state, cx| {
                if state.value().as_ref() != owned {
                    state.set_value(owned, window, cx);
                }
            });
        }
    }

    pub(super) fn toggle_sort(&mut self, sort_key: &str, cx: &mut Context<Self>) {
        if self.sort == sort_key {
            self.direction = self.direction.toggle();
        } else {
            self.sort = sort_key.to_string();
            self.direction = SortDirection::Desc;
        }
        crate::ui::table::update_preferences("library-matches", cx, |prefs| {
            prefs.sort = Some(crate::local_state::TableSort::new(
                self.sort.clone(),
                self.direction == SortDirection::Desc,
            ));
        });
        self.page = 1;
        self.sync_match_table(current_locale(cx), cx);
        self.load_matches(cx);
        cx.notify();
    }

    pub(super) fn set_page_size(&mut self, size: usize, cx: &mut Context<Self>) {
        if self.page_size == size {
            return;
        }
        self.page_size = size;
        save_page_size("library-matches", size, cx);
        self.match_table
            .update(cx, |table, cx| table.scroll_to_row(0, cx));
        self.page = 1;
        self.load_matches(cx);
        cx.notify();
    }

    pub(super) fn go_to_page(&mut self, target_page: usize, cx: &mut Context<Self>) {
        let next = target_page.max(1);
        if self.page == next {
            return;
        }
        self.page = next;
        self.match_table
            .update(cx, |table, cx| table.scroll_to_row(0, cx));
        self.load_matches(cx);
        cx.notify();
    }

    pub(super) fn open_library_match(&mut self, m: &DatabaseMatch, cx: &mut Context<Self>) {
        cx.emit(row_open_event(m));
    }

    pub(super) fn emit_resume_play(&mut self, session_id: Uuid, cx: &mut Context<Self>) {
        cx.emit(WorkspaceEvent::OpenPlaySession {
            session_id,
            resume: true,
        });
    }

    pub(super) fn select_duplicate_copies(&mut self, cx: &mut Context<Self>) {
        self.selection
            .select_duplicate_copies(&self.duplicates.groups);
        self.sync_match_rows(cx);
        cx.notify();
    }

    pub(super) fn select_duplicate_copies_smart(&mut self, cx: &mut Context<Self>) {
        self.selection
            .select_duplicate_copies_smart(&self.duplicates.groups);
        self.show_selection = true;
        self.sync_match_rows(cx);
        cx.notify();
    }

    pub(super) fn cancel_bulk_jobs(&mut self, job_ids: Vec<Uuid>, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        if job_ids.is_empty() {
            return;
        }
        let task = TokioBridge::write(cx, move || async move {
            let mut updated = Vec::new();
            for id in job_ids {
                if let Ok(job) = facade.cancel_job(id).await {
                    updated.push(neondojo::databases::LibraryBulkJobStatus::from(&job));
                }
            }
            updated
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |ws, cx| {
                match result {
                    Ok(updated) => {
                        for job in updated {
                            ws.bulk_tracker.apply_single(job);
                        }
                    }
                    Err(err) => {
                        ws.action_notice = Some(format_task_interruption(current_locale(cx), &err));
                    }
                }
                ws.persist_library_prefs(cx);
                ws.sync_job_watcher(cx);
                ws.load_matches(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn analyze_unanalyzed_in_database(
        &mut self,
        database_id: Option<Uuid>,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let query = self.applied_filters.to_library_query(
            database_id,
            &self.sort,
            self.direction,
            1,
            self.page_size,
        );
        let epoch = self.matches_epoch;
        let task = TokioBridge::read(cx, move || async move {
            facade.filtered_analysis_ids(query).await
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |ws, cx| {
                if epoch != ws.matches_epoch {
                    return;
                }
                let locale = current_locale(cx);
                match format_facade_task_result(locale, result) {
                    Ok(ids) if !ids.is_empty() => ws.start_bulk_analysis(ids, cx),
                    Ok(_) => {
                        ws.action_notice = Some(I18n::t(locale, "library", "noneEligible").into())
                    }
                    Err(err) => ws.load_error = Some(err.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn apply_saved_filter(
        &mut self,
        saved: &SavedLibraryFilter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next_filters = LibraryFilterState::from_library_query(&saved.definition.query);
        self.selected_database_id = saved.definition.query.database_id;
        self.draft_filters = next_filters.clone();
        self.applied_filters = next_filters;
        self.position_draft = self.applied_filters.position_id.clone();
        self.position_error = None;
        if let Some(sort) = &saved.definition.query.sort {
            self.sort = sort.clone();
        }
        if let Some(dir) = &saved.definition.query.direction {
            self.direction = if dir == "asc" {
                SortDirection::Asc
            } else {
                SortDirection::Desc
            };
        }
        self.active_saved_filter_id = Some(saved.id);
        self.page = 1;
        self.selection.clear();
        self.focused_row = None;
        self.selection_anchor = None;
        self.sync_filter_inputs_to_window(window, cx);
        self.persist_library_prefs(cx);
        self.load_matches(cx);
        cx.notify();
    }

    pub(super) fn delete_saved_filter(&mut self, id: Uuid, version: i64, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let task = TokioBridge::write(cx, move || async move {
            facade.delete_library_filter(id, version).await
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |ws, cx| {
                match format_facade_task_result(current_locale(cx), result) {
                    Ok(()) => {
                        if ws.active_saved_filter_id == Some(id) {
                            ws.active_saved_filter_id = None;
                        }
                    }
                    Err(err) => ws.action_notice = Some(err),
                }
                // A conflict means the list is stale, so reload it after a failure too.
                ws.load_saved_filters(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn apply_batch_action_response(
        &mut self,
        response: &ActionResponse,
        cx: &mut Context<Self>,
    ) {
        let summary = self.selection.retain_failed(response);
        self.sync_match_rows(cx);
        if !response.results.is_empty() {
            self.last_batch_banner = Some(BatchResult::Actions(summary));
        }
        let changed = response.results.iter().map(|item| item.match_id).collect();
        self.on_library_mutation_completed(ChangedMatches::Some(changed), cx);
    }

    /// Reloads the library and tells other workspaces which existing matches
    /// the change may have deleted or edited.
    pub(super) fn on_library_mutation_completed(
        &mut self,
        changed: ChangedMatches,
        cx: &mut Context<Self>,
    ) {
        self.reload_all(cx);
        if self.active_search_panel == Some(SearchPanelKind::Duplicates) && self.duplicates.searched
        {
            self.load_duplicates(false, cx);
        }
        cx.emit(WorkspaceEvent::LibraryMutated { changed });
        cx.notify();
    }

    pub(super) fn track_bulk_analysis_jobs(
        &mut self,
        jobs: &[(Job, Uuid)],
        continues_batch: bool,
        cx: &mut Context<Self>,
    ) {
        self.bulk_tracker.track_jobs(jobs, continues_batch);
        self.load_databases(cx);
        self.persist_library_prefs(cx);
        self.load_matches(cx);
        self.sync_job_watcher(cx);
        cx.notify();
    }

    // ── Backend Async Queries (TokioBridge + Epoch Guards) ───────────────────

    pub(super) fn reload_all(&mut self, cx: &mut Context<Self>) {
        self.detail_cache.clear();
        self.stop_inspector();
        if self.visible
            && self.restore_watch.is_none()
            && let Some(facade) = self.facade.clone()
        {
            let subscribed = TokioBridge::read(cx, move || async move {
                facade.state().subscribe_database_restores()
            });
            self.restore_watch = Some(cx.spawn(async move |this, cx| {
                let Ok(mut restores) = subscribed.await else {
                    return;
                };
                // Cover a restore committed between the initial query and subscription.
                restores.mark_changed();
                while restores.changed().await.is_ok() {
                    if this
                        .update(cx, |ws, cx| ws.refresh_on_library_mutated(cx))
                        .is_err()
                    {
                        break;
                    }
                }
            }));
        }
        self.load_databases(cx);
        self.load_saved_filters(cx);
        self.load_matches(cx);
    }

    pub(super) fn load_saved_filters(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        self.saved_filters_epoch = self.saved_filters_epoch.wrapping_add(1);
        let epoch = self.saved_filters_epoch;

        let (tx, rx) = tokio::sync::oneshot::channel();
        let read_task = TokioBridge::read(cx, move || async move {
            let res = facade.list_saved_library_filters().await;
            let _ = tx.send(res);
        });
        self._saved_filters_task = Some(read_task);

        cx.spawn(async move |this, cx| {
            let Ok(Ok(filters)) = rx.await else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                if ws.saved_filters_epoch != epoch {
                    return;
                }
                if let Some(active) = ws.active_saved_filter_id
                    && !filters.iter().any(|f| f.id == active)
                {
                    ws.active_saved_filter_id = None;
                }
                ws.saved_filters = filters.into();
                cx.notify();
            });
        })
        .detach();
    }

    fn load_databases(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        self.db_epoch = self.db_epoch.wrapping_add(1);
        let epoch = self.db_epoch;
        let locale = current_locale(cx);

        let (tx, rx) = tokio::sync::oneshot::channel();
        let read_task = TokioBridge::read(cx, move || async move {
            let res = tokio::join!(facade.list_databases(), facade.get_my_player_profile());
            let _ = tx.send(res);
        });
        self._databases_task = Some(read_task);

        cx.spawn(async move |this, cx| {
            let Ok((result, profile)) = rx.await else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                if ws.db_epoch != epoch {
                    return;
                }
                match result {
                    Ok(dbs) => {
                        if let Some(sel) = ws.selected_database_id
                            && !dbs.iter().any(|d| d.id == sel)
                        {
                            ws.selected_database_id = None;
                            ws.persist_library_prefs(cx);
                            ws.page = 1;
                            ws.load_matches(cx);
                        }
                        match profile {
                            Ok(me) => {
                                ws.my_profile = me.profile.as_ref().map(|p| p.id);
                                ws.my_profile_name = me.profile.map(|p| p.name);
                            }
                            Err(e) => ws.action_notice = Some(format_domain_error(locale, &e)),
                        }
                        ws.databases = dbs.into();
                        ws.sync_match_rows(cx);
                        cx.notify();
                    }
                    Err(err) => {
                        ws.load_error = Some(SharedString::from(format_domain_error(locale, &err)));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn load_matches(&mut self, cx: &mut Context<Self>) {
        self.insights = None;
        self.insights_task = None;
        self.comparison.clear();
        let Some(facade) = self.facade.clone() else {
            self.loading_matches = false;
            self.sync_match_rows(cx);
            return;
        };
        self.matches_epoch = self.matches_epoch.wrapping_add(1);
        let epoch = self.matches_epoch;
        let query = self.applied_filters.to_library_query(
            self.selected_database_id,
            &self.sort,
            self.direction,
            self.page,
            self.page_size,
        );
        let locale = current_locale(cx);
        self.pending_job_refresh = false;
        self.loading_matches = true;
        self.sync_match_rows(cx);
        self.load_error = None;
        cx.notify();

        let (tx, rx) = tokio::sync::oneshot::channel();
        let read_task = TokioBridge::read(cx, move || async move {
            let result = tokio::join!(facade.search_matches(query), facade.annotation_tag_styles());
            let _ = tx.send(result);
        });
        self._matches_task = Some(read_task);

        cx.spawn(async move |this, cx| {
            let reply = rx.await;
            let _ = this.update(cx, |ws, cx| {
                if ws.matches_epoch != epoch {
                    return;
                }
                ws.loading_matches = false;
                let Ok((result, styles)) = reply else {
                    ws.load_error = Some(task_interrupted_message(locale).into());
                    ws.sync_match_rows(cx);
                    cx.notify();
                    return;
                };
                if let Ok(styles) = styles {
                    ws.tag_styles = styles.into();
                }
                match result {
                    Ok(page) => {
                        let last = (page.total.unwrap_or(0) as usize)
                            .div_ceil(ws.page_size)
                            .max(1);
                        if page.items.is_empty() && ws.page > last {
                            ws.go_to_page(last, cx);
                            return;
                        }
                        ws.focused_row =
                            state::restore_row(&ws.matches, ws.focused_row, &page.items);
                        ws.selection_anchor =
                            state::restore_row(&ws.matches, ws.selection_anchor, &page.items);
                        ws.selection.sync_visible_page(&page.items);
                        ws.matches = page.items.into();
                        ws.total_matches = page.total;
                        ws.load_error = None;
                        if ws.inspector_open && ws.visible {
                            if ws.focused_row.is_none() && !ws.matches.is_empty() {
                                ws.focused_row = Some(0);
                            }
                            if let Some(m) = ws.focused_match() {
                                ws.load_inspector_details(m.id, cx);
                            } else {
                                ws.set_focused_row(None, false, cx);
                            }
                        }
                        ws.sync_job_watcher(cx);
                    }
                    Err(err) => {
                        ws.load_error = Some(SharedString::from(format_domain_error(locale, &err)));
                    }
                }
                ws.sync_match_rows(cx);
                if ws.visible && ws.pending_job_refresh {
                    ws.load_matches(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn search_notes_by_exact_tag(
        &mut self,
        tag: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notes_search.exact_tag = tag.clone();
        self.inputs.notes_tag.update(cx, |state, cx| {
            state.set_value(tag, window, cx);
        });
        self.run_notes_search(1, cx);
    }

    pub(super) fn run_notes_search(&mut self, page: usize, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        if let Err(err) = self.notes_search.validate(locale) {
            self.notes_search.error = Some(err);
            cx.notify();
            return;
        }
        let Some(facade) = self.facade.clone() else {
            return;
        };
        self.notes_epoch = self.notes_epoch.wrapping_add(1);
        let epoch = self.notes_epoch;
        self.notes_search.page = page.max(1);
        self.notes_search.loading = true;
        self.notes_search.error = None;
        let query = self.notes_search.to_query(self.selected_database_id);
        cx.notify();

        let (tx, rx) = tokio::sync::oneshot::channel();
        let read_task = TokioBridge::read(cx, move || async move {
            let res = facade.search_annotations(query).await;
            let _ = tx.send(res);
        });
        self._notes_task = Some(read_task);

        cx.spawn(async move |this, cx| {
            let result = format_facade_reply(locale, rx.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.notes_epoch != epoch {
                    return;
                }
                ws.notes_search.loading = false;
                ws.notes_search.searched = true;
                match result {
                    Ok(page) => {
                        ws.notes_search.hits = page.items;
                        ws.notes_search.total = page.total;
                        ws.notes_search.error = None;
                    }
                    Err(err) => {
                        ws.notes_search.error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn open_annotation_hit(&mut self, hit: AnnotationHit, cx: &mut Context<Self>) {
        let event = match (hit.target_kind, hit.game_no) {
            (AnnotationKind::Move, Some(game_no)) => WorkspaceEvent::OpenRecordedMoveInAnalysis {
                match_id: hit.match_uuid,
                game_no,
                move_id: hit.target_id,
            },
            (kind, game_no) => WorkspaceEvent::OpenMatchInAnalysis {
                match_id: hit.match_uuid,
                game_no,
                position_id: (kind == AnnotationKind::Position).then_some(hit.target_id),
                decision_no: None,
            },
        };
        cx.emit(event);
    }

    pub(super) fn load_duplicates(&mut self, append: bool, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let after = if append {
            match self.duplicates.next_cursor.clone() {
                Some(cursor) => Some(cursor),
                None => return,
            }
        } else {
            None
        };

        self.duplicates_epoch = self.duplicates_epoch.wrapping_add(1);
        let epoch = self.duplicates_epoch;
        let locale = current_locale(cx);
        if append {
            self.duplicates.loading_more = true;
        } else {
            self.duplicates.loading = true;
            self.duplicates.error = None;
        }
        let query = DuplicateMatchQuery {
            database_id: self.selected_database_id,
            after,
            limit: Some(DUPLICATES_PAGE_SIZE as i64),
        };
        cx.notify();

        let (tx, rx) = tokio::sync::oneshot::channel();
        let read_task = TokioBridge::read(cx, move || async move {
            let res = facade.find_duplicates(query).await;
            let _ = tx.send(res);
        });
        self._duplicates_task = Some(read_task);

        cx.spawn(async move |this, cx| {
            let result = format_facade_reply(locale, rx.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.duplicates_epoch != epoch {
                    return;
                }
                ws.duplicates.loading = false;
                ws.duplicates.loading_more = false;
                ws.duplicates.searched = true;
                match result {
                    Ok(page) => {
                        if append {
                            ws.duplicates.groups.extend(page.groups);
                        } else {
                            ws.duplicates.groups = page.groups;
                        }
                        ws.duplicates.next_cursor = page.next_cursor;
                        ws.duplicates.total_groups = page.total_groups;
                        ws.duplicates.total_matches = page.total_matches;
                        ws.duplicates.error = None;
                    }
                    Err(err) => {
                        ws.duplicates.error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ── Native File / Folder Import Flow ─────────────────────────────────────

    pub(super) fn prompt_import_files(&mut self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(SharedString::from(I18n::t(
                locale,
                "app",
                "app.importPlain",
            ))),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.import_paths(paths, cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn prompt_import_folder(&mut self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from(I18n::t(
                locale,
                "library",
                "importFolder",
            ))),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.import_paths(paths, cx);
                });
            }
        })
        .detach();
    }

    pub(crate) fn start_import_batch(&mut self, batch: DroppedMatchBatch, cx: &mut Context<Self>) {
        self.import_result_list.reset(0);
        let locale = current_locale(cx);
        let target_db_id = self.effective_import_database_id();
        let dest_name = target_db_id
            .and_then(|id| self.databases.iter().find(|d| d.id == id))
            .map(|db| database_display_name(db, locale))
            .unwrap_or_else(|| I18n::t(locale, "library", "unsorted").to_string());

        if batch.accepted.is_empty() {
            let mut run = ImportRunState::start(
                0,
                batch.skipped_unsupported,
                batch.ignored_hidden,
                dest_name,
            );
            run.error = Some(I18n::t(locale, "library", "importFolderEmpty").to_string());
            self.import_run = Some(run);
            cx.notify();
            return;
        }

        let Some(facade) = self.facade.clone() else {
            let mut run = ImportRunState::start(
                batch.accepted.len(),
                batch.skipped_unsupported,
                batch.ignored_hidden,
                dest_name,
            );
            run.finish(false);
            run.error = Some(I18n::t(locale, "library", "importDatabaseNotReady").to_string());
            self.import_run = Some(run);
            cx.notify();
            return;
        };

        let mut run = ImportRunState::start(
            batch.accepted.len(),
            batch.skipped_unsupported,
            batch.ignored_hidden,
            dest_name,
        );
        run.open_single_match = batch.single_file && self.visible;
        let run_id = Arc::clone(&run.cancel_flag);
        let cancel_flag = Arc::clone(&run.cancel_flag);
        self.import_run = Some(run);
        cx.notify();

        let files = batch.accepted;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(Option<ImportFileRow>, bool)>();

        TokioBridge::write(cx, move || async move {
            let mut stopped = false;
            for file in files {
                if cancel_flag.load(Ordering::SeqCst) {
                    stopped = true;
                    break;
                }
                let res = facade.import_match_path(&file.path, target_db_id).await;

                let status = match res {
                    Ok(resp) if resp.duplicate => ImportFileStatus::Duplicate {
                        match_id: resp.r#match.id,
                        warnings: resp.warnings,
                    },
                    Ok(resp) => ImportFileStatus::Imported {
                        match_id: resp.r#match.id,
                        position_count: resp.r#match.position_count,
                        warnings: resp.warnings,
                    },
                    Err(err) => ImportFileStatus::Failed(format_domain_error(locale, &err)),
                };
                if tx
                    .send((
                        Some(ImportFileRow {
                            path: file.path,
                            display_name: file.display_name,
                            status,
                        }),
                        false,
                    ))
                    .is_err()
                {
                    return;
                }
            }
            let _ = tx.send((None, stopped));
        })
        .detach();

        cx.spawn(async move |this, cx| {
            while let Some((maybe_row, stopped)) = rx.recv().await {
                let alive = this
                    .update(cx, |ws, cx| {
                        let Some(run) = ws
                            .import_run
                            .as_mut()
                            .filter(|r| Arc::ptr_eq(&r.cancel_flag, &run_id))
                        else {
                            // A newer import owns the panel. Refresh the library when this run finishes.
                            if maybe_row.is_none() {
                                ws.on_library_mutation_completed(ChangedMatches::None, cx);
                            }
                            return;
                        };
                        if let Some(row) = maybe_row {
                            run.record_row(row);
                        } else {
                            run.finish(stopped);
                            let open = run.completed_match_to_open();
                            if run.imported > 0 || run.duplicates > 0 {
                                ws.on_library_mutation_completed(ChangedMatches::None, cx);
                            }
                            if let Some(match_id) = open {
                                cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                                    match_id,
                                    game_no: None,
                                    position_id: None,
                                    decision_no: None,
                                });
                            }
                        }
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    // ── Deferred Pending Operations (Window-Dependent) ───────────────────────

    fn flush_pending_window_actions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(val) = self.pending_position_input_sync.take() {
            self.inputs.position_id.update(cx, |state, cx| {
                if state.value().as_ref() != val {
                    state.set_value(val, window, cx);
                }
            });
        }

        if let Some(match_ids) = self.pending_bulk_analysis_ids.take() {
            let mut resolved = Vec::new();
            let mut missing_ids = Vec::new();
            for id in match_ids {
                if let Some(found) = self
                    .matches
                    .iter()
                    .chain(self.selection.items().iter())
                    .find(|m| m.id == id)
                {
                    resolved.push(clone_database_match(found));
                } else {
                    missing_ids.push(id);
                }
            }

            let entity = cx.entity();
            if missing_ids.is_empty() {
                let analyzable: Vec<_> = resolved
                    .iter()
                    .filter(|m| can_analyze_match(m))
                    .map(clone_database_match)
                    .collect();
                let unavailable = resolved.len().saturating_sub(analyzable.len());
                if !analyzable.is_empty() {
                    window.defer(cx, move |window, cx| {
                        entity.update(cx, |ws, cx| {
                            ws.open_bulk_analysis_modal(analyzable, unavailable, window, cx);
                        });
                    });
                }
            } else if let Some(facade) = self.facade.clone() {
                let window_handle = window.window_handle();
                let epoch = self.preparation_epoch;
                let total = resolved.len() + missing_ids.len();
                self.preparation_progress = Some((resolved.len(), total));
                let (tx, mut rx) = tokio::sync::mpsc::channel(2);
                self.bulk_preparation = Some(TokioBridge::read(cx, move || async move {
                    for chunk in missing_ids.chunks(state::MAX_SELECTION) {
                        let rows = facade.get_match_edit_rows(chunk.to_vec()).await;
                        let failed = rows.is_err();
                        if tx.send(rows).await.is_err() || failed {
                            return;
                        }
                    }
                }));
                cx.spawn(async move |this, cx| {
                    while let Some(result) = rx.recv().await {
                        let rows = match result {
                            Ok(rows) => rows,
                            Err(e) => {
                                let _ = this.update(cx, |ws, cx| {
                                    if ws.preparation_epoch == epoch
                                        && ws.bulk_preparation.take().is_some()
                                    {
                                        ws.preparation_progress = None;
                                        ws.load_error = Some(
                                            format_domain_error(current_locale(cx), &e).into(),
                                        );
                                        cx.notify();
                                    }
                                });
                                return;
                            }
                        };
                        resolved.extend(rows);
                        if !this
                            .update(cx, |ws, cx| {
                                if ws.preparation_epoch != epoch || ws.bulk_preparation.is_none() {
                                    return false;
                                }
                                ws.preparation_progress = Some((resolved.len(), total));
                                cx.notify();
                                true
                            })
                            .unwrap_or(false)
                        {
                            return;
                        }
                    }
                    let _ = window_handle.update(cx, |_, window, cx| {
                        let _ = this.update(cx, |ws, cx| {
                            if epoch != ws.preparation_epoch || ws.bulk_preparation.take().is_none()
                            {
                                return;
                            }
                            ws.preparation_progress = None;
                            if resolved.len() == total {
                                resolved.retain(can_analyze_match);
                                let unavailable = total - resolved.len();
                                if !resolved.is_empty() {
                                    ws.open_bulk_analysis_modal(resolved, unavailable, window, cx);
                                }
                            } else {
                                // Deleted matches end the read with an error, so a short result
                                // means the task itself ended early.
                                ws.load_error =
                                    Some(task_interrupted_message(current_locale(cx)).into());
                            }
                            cx.notify();
                        });
                    });
                })
                .detach();
            }
        }
    }

    // ── Test-Only Inspection & Seeding Helpers ───────────────────────────────

    #[cfg(test)]
    pub(super) fn seed_test_data(
        &mut self,
        cx: &mut Context<Self>,
        databases: Vec<Database>,
        matches: Vec<DatabaseMatch>,
    ) {
        self.databases = databases.into();
        self.total_matches = Some(matches.len() as i64);
        self.matches = matches.into();
        self.loading_matches = false;
        self.load_error = None;
        self.sync_match_rows(cx);
    }
}

impl LibraryWorkspace {
    fn set_sidebar_width(&mut self, width: f32, persist: bool, cx: &mut Context<Self>) {
        let clamped = width.clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
        if (self.sidebar_width - clamped).abs() >= 0.5 || persist {
            self.sidebar_width = clamped;
            if persist {
                self.persist_library_prefs(cx);
            }
            cx.notify();
        }
    }

    fn set_inspector_width(&mut self, width: f32, persist: bool, cx: &mut Context<Self>) {
        let clamped = width.clamp(INSPECTOR_MIN_WIDTH, INSPECTOR_MAX_WIDTH);
        if (self.inspector_width - clamped).abs() >= 0.5 || persist {
            self.inspector_width = clamped;
            if persist {
                self.persist_library_prefs(cx);
            }
            cx.notify();
        }
    }

    fn render_sidebar_splitter(
        &self,
        p: crate::theme::NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .w(px(SPLITTER_WIDTH))
            .h_full()
            .flex_shrink_0()
            .h_flex()
            .items_center()
            .justify_center()
            .child(
                vertical_splitter(
                    "library-sidebar-splitter",
                    &self.sidebar_splitter_focus,
                    I18n::t(locale, "library", "resizeSidebar"),
                    SPLITTER_WIDTH,
                    self.sidebar_dragging,
                    p,
                )
                .on_action(cx.listener(|ws, _: &SplitterShrink, _, cx| {
                    ws.set_sidebar_width(ws.sidebar_width - SPLITTER_STEP, true, cx);
                }))
                .on_action(cx.listener(|ws, _: &SplitterGrow, _, cx| {
                    ws.set_sidebar_width(ws.sidebar_width + SPLITTER_STEP, true, cx);
                }))
                .on_action(cx.listener(|ws, _: &SplitterShrinkFast, _, cx| {
                    ws.set_sidebar_width(ws.sidebar_width - SPLITTER_STEP_FAST, true, cx);
                }))
                .on_action(cx.listener(|ws, _: &SplitterGrowFast, _, cx| {
                    ws.set_sidebar_width(ws.sidebar_width + SPLITTER_STEP_FAST, true, cx);
                }))
                .on_action(cx.listener(|ws, _: &SplitterMin, _, cx| {
                    ws.set_sidebar_width(SIDEBAR_MIN_WIDTH, true, cx);
                }))
                .on_action(cx.listener(|ws, _: &SplitterMax, _, cx| {
                    ws.set_sidebar_width(SIDEBAR_MAX_WIDTH, true, cx);
                }))
                .on_action(cx.listener(|ws, _: &SplitterReset, _, cx| {
                    ws.set_sidebar_width(SIDEBAR_DEFAULT_WIDTH, true, cx);
                }))
                .on_key_down(cx.listener(|ws, ev: &KeyDownEvent, _, cx| {
                    if ev.keystroke.key == "escape" && ws.sidebar_dragging {
                        ws.sidebar_dragging = false;
                        ws.set_sidebar_width(ws.sidebar_drag_saved_width, true, cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|ws, ev: &MouseDownEvent, _, cx| {
                        if ev.click_count >= 2 {
                            ws.sidebar_dragging = false;
                            ws.set_sidebar_width(SIDEBAR_DEFAULT_WIDTH, true, cx);
                        } else {
                            ws.sidebar_dragging = true;
                            ws.sidebar_drag_start_x = f32::from(ev.position.x);
                            ws.sidebar_drag_start_width = ws.sidebar_width;
                            ws.sidebar_drag_saved_width = ws.sidebar_width;
                            cx.notify();
                        }
                    }),
                ),
            )
    }

    fn render_inspector_splitter(
        &self,
        p: crate::theme::NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .w(px(SPLITTER_WIDTH))
            .h_full()
            .flex_shrink_0()
            .h_flex()
            .items_center()
            .justify_center()
            .child(
                vertical_splitter(
                    "library-inspector-splitter",
                    &self.inspector_splitter_focus,
                    I18n::t(locale, "library", "resizeInspector"),
                    SPLITTER_WIDTH,
                    self.inspector_dragging,
                    p,
                )
                .on_action(cx.listener(|ws, _: &SplitterShrink, _, cx| {
                    ws.set_inspector_width(ws.inspector_width + SPLITTER_STEP, true, cx);
                }))
                .on_action(cx.listener(|ws, _: &SplitterGrow, _, cx| {
                    ws.set_inspector_width(ws.inspector_width - SPLITTER_STEP, true, cx);
                }))
                .on_action(cx.listener(|ws, _: &SplitterShrinkFast, _, cx| {
                    ws.set_inspector_width(ws.inspector_width + SPLITTER_STEP_FAST, true, cx);
                }))
                .on_action(cx.listener(|ws, _: &SplitterGrowFast, _, cx| {
                    ws.set_inspector_width(ws.inspector_width - SPLITTER_STEP_FAST, true, cx);
                }))
                .on_action(cx.listener(|ws, _: &SplitterMin, _, cx| {
                    ws.set_inspector_width(INSPECTOR_MAX_WIDTH, true, cx);
                }))
                .on_action(cx.listener(|ws, _: &SplitterMax, _, cx| {
                    ws.set_inspector_width(INSPECTOR_MIN_WIDTH, true, cx);
                }))
                .on_action(cx.listener(|ws, _: &SplitterReset, _, cx| {
                    ws.set_inspector_width(INSPECTOR_DEFAULT_WIDTH, true, cx);
                }))
                .on_key_down(cx.listener(|ws, ev: &KeyDownEvent, _, cx| {
                    if ev.keystroke.key == "escape" && ws.inspector_dragging {
                        ws.inspector_dragging = false;
                        ws.set_inspector_width(ws.inspector_drag_saved_width, true, cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|ws, ev: &MouseDownEvent, _, cx| {
                        if ev.click_count >= 2 {
                            ws.inspector_dragging = false;
                            ws.set_inspector_width(INSPECTOR_DEFAULT_WIDTH, true, cx);
                        } else {
                            ws.inspector_dragging = true;
                            ws.inspector_drag_start_x = f32::from(ev.position.x);
                            ws.inspector_drag_start_width = ws.inspector_width;
                            ws.inspector_drag_saved_width = ws.inspector_width;
                            cx.notify();
                        }
                    }),
                ),
            )
    }
}

impl Render for LibraryWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.flush_pending_window_actions(window, cx);
        let left = if self.sidebar_collapsed {
            0.
        } else {
            self.sidebar_width + SPLITTER_WIDTH
        };
        let right = if self.inspector_open {
            self.inspector_width + SPLITTER_WIDTH
        } else {
            0.
        };
        let width = (f32::from(window.viewport_size().width) - left - right - 28.).max(1.) as u32;
        if self.center_width != width {
            self.center_width = width;
            self.sync_match_table(current_locale(cx), cx);
        }

        let p = NeonTheme::current_palette(cx);
        let locale: Locale = current_locale(cx);
        let import_running = self.import_run.as_ref().is_some_and(|r| r.running);
        let ent_drop = cx.entity();

        div()
            .id("library-workspace")
            .test_support()
            .track_focus(&self.focus_handle)
            .key_context(CTX_LIBRARY)
            .h_flex()
            .size_full()
            .min_h(px(0.0))
            .bg(p.bg)
            .text_color(p.text)
            .on_mouse_move(cx.listener(|ws, ev: &MouseMoveEvent, _, cx| {
                if ws.sidebar_dragging {
                    let delta = f32::from(ev.position.x) - ws.sidebar_drag_start_x;
                    ws.set_sidebar_width(ws.sidebar_drag_start_width + delta, false, cx);
                } else if ws.inspector_dragging {
                    let delta = ws.inspector_drag_start_x - f32::from(ev.position.x);
                    ws.set_inspector_width(ws.inspector_drag_start_width + delta, false, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|ws, _: &MouseUpEvent, _, cx| {
                    if ws.sidebar_dragging {
                        ws.sidebar_dragging = false;
                        ws.set_sidebar_width(ws.sidebar_width, true, cx);
                    }
                    if ws.inspector_dragging {
                        ws.inspector_dragging = false;
                        ws.set_inspector_width(ws.inspector_width, true, cx);
                    }
                }),
            )
            .when(!import_running, |this| {
                this.drag_over::<gpui_kit::ExternalPaths>(move |style, _, _, _| {
                    style.border_2().border_color(p.accent)
                })
                .on_drop::<gpui_kit::ExternalPaths>(move |paths, _window, cx| {
                    let dropped = paths.paths().to_vec();
                    ent_drop.update(cx, |ws, cx| ws.import_paths(dropped, cx));
                })
            })
            .when(!self.sidebar_collapsed, |el| {
                el.child(self.render_database_sidebar(p, locale, window, cx))
                    .child(self.render_sidebar_splitter(p, locale, cx))
            })
            .child(
                div()
                    .id("library-main-pane")
                    .v_flex()
                    .flex_1()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .h_full()
                    .p(px(14.0))
                    .gap(px(8.0))
                    .child(self.render_import_header(p, locale, window, cx))
                    .child(self.render_search_section(p, locale, window, cx))
                    .child(self.render_toolbar_and_batch_bar(p, locale, cx))
                    .child(self.render_match_table_section(p, locale, cx)),
            )
            .when(self.inspector_open, |el| {
                el.child(self.render_inspector_splitter(p, locale, cx))
                    .child(self.render_match_inspector(p, locale, cx))
            })
    }
}
