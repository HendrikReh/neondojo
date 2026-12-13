//! Similar Positions & Practice sub-view.
//!
//! Features:
//! - Pip-distance search (up to 50 hits, 25/page pagination, 4 toggles: `same_dice`,
//!   `same_score`, `same_cube`, `include_current_match`) via `facade.find_similar_positions`
//! - Right-hand `BoardView` preview + Open in Analysis (`WorkspaceEvent::OpenMatchInAnalysis`)
//! - Interactive click-to-move practice modal (`BoardView` + synchronous
//!   `neondojo_rules::backgammon` legal turns), **Your Move vs Best Play** arrow
//!   overlay toggle (`BoardViewMode::Arrows`), Skip-while-scoring, and **Retry Missed Moves**
//! - Custom GPUI `canvas()` [`SimilarPracticeChartView`] above the paginated practice history
//! - Persisted failed-save retry queue stored in `LocalUiState::study.pending_similar_practice`
//!   with automatic startup/visibility flush and manual **Retry save** recovery

use super::practice_board::{CheckerPracticeDraft, position_to_board_position};
use super::practice_chart::SimilarPracticeChartView;
use super::saved_dialogs::PositionDeckTransferDialog;
use super::{PreviewSplitterState, spawn_facade_read, spawn_facade_write};
use crate::app_context::{DesktopAppContext, themed_board};
use crate::events::WorkspaceEvent;
use crate::i18n::{current_locale, format_domain_error, format_facade_task_result};
use crate::local_state::{LocalUiState, PendingSimilarPractice, PracticeStore};
use crate::review::preview_controls::{ArrowComparisonTarget, move_preview_radios};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, EmptyState, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{
    ModalBusyLock, ModalConfig, ModalSize, open_library_dialog, open_modal_dialog,
};
use crate::ui::pagination::NumberedSearchPagination;
use crate::ui::table::{
    self,
    ColumnWidth::{Fill, Fixed},
};
use chrono::{DateTime, Utc};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, FontWeight, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    base::StyledExt,
    component::{
        WindowExt,
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
        radio::RadioGroup,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::domain_error::{DomainError, ErrorKind};
use neondojo::facade::BackendFacade;
use neondojo::model::Position;
use neondojo::similar_positions::{
    CheckerPracticeAnswer, CheckerPracticeMove, CheckerPracticeScore, SaveSimilarPracticeSummary,
    SimilarHit, SimilarPracticeSummary, SimilarQuery,
};
use neondojo_board::{BoardEvent, BoardView, BoardViewMode, decode_match_context};
use neondojo_i18n::{
    I18n, Locale, Param, format_datetime_medium_local, format_decimal, format_equity, format_int,
    localize_decision,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// Similar-position results shown per page (backend returns up to 50 nearest hits).
pub const SIMILAR_PAGE_SIZE: usize = 25;

/// Clones a [`SimilarHit`] without modifying the backend crate.
pub fn clone_similar_hit(hit: &SimilarHit) -> SimilarHit {
    SimilarHit {
        position: hit.position.clone(),
        match_name: hit.match_name.clone(),
        white: hit.white.clone(),
        black: hit.black.clone(),
        distance: hit.distance,
        equity_loss: hit.equity_loss,
    }
}

/// Clones a [`SimilarPracticeSummary`] without modifying the backend crate.
pub fn clone_practice_summary(summary: &SimilarPracticeSummary) -> SimilarPracticeSummary {
    SimilarPracticeSummary {
        id: summary.id,
        completed_at: summary.completed_at,
        total_positions: summary.total_positions,
        scored_moves: summary.scored_moves,
        missed_moves: summary.missed_moves,
        total_equity_loss: summary.total_equity_loss,
        average_equity_loss: summary.average_equity_loss,
        is_retry: summary.is_retry,
    }
}

/// Serializable payload mirror of [`SaveSimilarPracticeSummary`] persisted in
/// [`LocalUiState::study.pending_similar_practice`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingPracticeSummaryPayload {
    pub id: Uuid,
    pub completed_at: DateTime<Utc>,
    pub total_positions: i32,
    pub losses: Vec<f64>,
    pub is_retry: bool,
}

impl PendingPracticeSummaryPayload {
    pub fn to_backend(&self) -> SaveSimilarPracticeSummary {
        SaveSimilarPracticeSummary {
            id: self.id,
            completed_at: self.completed_at,
            total_positions: self.total_positions,
            losses: self.losses.clone(),
            is_retry: self.is_retry,
        }
    }
}

/// Failed-save retry queue synced with [`LocalUiState::study.pending_similar_practice`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PendingSimilarPracticeQueue {
    store: Option<PracticeStore>,
    pub entries: Vec<PendingPracticeSummaryPayload>,
}

impl PendingSimilarPracticeQueue {
    /// Parses all valid pending practice summaries from [`LocalUiState`].
    pub fn load_from_local_state(state: &LocalUiState, store: Option<PracticeStore>) -> Self {
        let mut entries = Vec::new();
        let mut seen = HashSet::new();
        for raw in &state.study.pending_similar_practice {
            if store.is_none() || raw.store != store {
                continue;
            }
            let Ok(payload) =
                serde_json::from_str::<PendingPracticeSummaryPayload>(&raw.payload_json)
            else {
                continue;
            };
            if payload.id == raw.id && seen.insert(payload.id) {
                entries.push(payload);
            }
        }
        Self { store, entries }
    }

    /// Enqueues (or replaces by round ID) a completed round before saving to backend.
    pub fn enqueue(
        &mut self,
        payload: PendingPracticeSummaryPayload,
        state: &mut LocalUiState,
        path: Option<&Path>,
    ) -> anyhow::Result<()> {
        self.entries.retain(|e| e.id != payload.id);
        let payload_json = serde_json::to_string(&payload)?;
        state
            .study
            .pending_similar_practice
            .retain(|entry| entry.store != self.store || entry.id != payload.id);
        state
            .study
            .pending_similar_practice
            .push(PendingSimilarPractice {
                store: self.store.clone(),
                id: payload.id,
                payload_json,
            });
        self.entries.push(payload);
        if let Some(path) = path {
            state.save_debounced(path);
        }
        Ok(())
    }

    /// Removes a round from the retry queue once saved (or resolved).
    pub fn remove(
        &mut self,
        id: Uuid,
        state: &mut LocalUiState,
        path: Option<&Path>,
    ) -> anyhow::Result<()> {
        self.entries.retain(|e| e.id != id);
        state
            .study
            .pending_similar_practice
            .retain(|entry| entry.store != self.store || entry.id != id);
        if let Some(path) = path {
            state.save_debounced(path);
        }
        Ok(())
    }
}

/// Filter toggles for pip-distance similar position search.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SimilarSearchFilters {
    pub same_dice: bool,
    pub same_score: bool,
    pub same_cube: bool,
    pub include_current_match: bool,
}

impl SimilarSearchFilters {
    pub fn to_query(self) -> SimilarQuery {
        SimilarQuery {
            include_current_match: self.include_current_match,
            same_dice: self.same_dice,
            same_score: self.same_score,
            same_cube: self.same_cube,
        }
    }
}

/// Events emitted by [`SimilarPositionsView`] upward to [`super::PositionsWorkspace`].
#[derive(Debug, Clone)]
pub enum SimilarPositionsEvent {
    BackToSaved,
    Workspace(Box<WorkspaceEvent>),
}

/// Complete GPUI Similar Positions & Practice sub-view.
pub struct SimilarPositionsView {
    facade: Option<BackendFacade>,
    persist_path: Option<PathBuf>,
    visible: bool,
    history_loaded: bool,
    dirty: bool,
    table_focus: FocusHandle,

    // Source position & pip-distance search
    source: Option<(Position, String)>,
    filters: SimilarSearchFilters,
    hits: Vec<SimilarHit>,
    page: usize,
    selected_id: Option<Uuid>,
    loading: bool,
    search_error: Option<SharedString>,
    search_task: Option<gpui_kit::Task<()>>,
    preview_board: Entity<BoardView>,
    preview_show_target: bool,
    preview_bookmarked: Option<bool>,
    bookmark_busy: bool,
    bookmark_read: Option<gpui_kit::Task<()>>,
    splitter: PreviewSplitterState,

    // Cold-open Position ID lookup
    paste_id_input: Entity<InputState>,
    paste_id_error: Option<SharedString>,
    paste_lookup_task: Option<gpui_kit::Task<()>>,

    // Practice history, chart & persisted failed-save retry queue
    history: Vec<SimilarPracticeSummary>,
    history_next_cursor: Option<Uuid>,
    loading_history: bool,
    history_error: Option<(SharedString, Option<Uuid>)>,
    history_task: Option<gpui_kit::Task<()>>,
    chart: Entity<SimilarPracticeChartView>,
    pending_queue: PendingSimilarPracticeQueue,
    flushing_pending: bool,
    pending_retry_error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

async fn save_pending(
    facade: BackendFacade,
    items: Vec<PendingPracticeSummaryPayload>,
) -> (Vec<Uuid>, Option<DomainError>) {
    let mut succeeded = Vec::new();
    let mut first_error = None;
    for item in items {
        match facade
            .save_similar_practice_summary(item.to_backend())
            .await
        {
            Ok(_) => succeeded.push(item.id),
            Err(err) if err.kind == ErrorKind::Conflict => {
                // Round ID already saved previously with different payload: drop stuck entry
                succeeded.push(item.id);
            }
            Err(err) => {
                if first_error.is_none() {
                    first_error = Some(err);
                }
            }
        }
    }
    (succeeded, first_error)
}

fn practice_store(facade: &BackendFacade) -> Option<PracticeStore> {
    facade
        .library_root()
        .map(|root| PracticeStore::Library(root.to_owned()))
}

impl EventEmitter<SimilarPositionsEvent> for SimilarPositionsView {}

impl SimilarPositionsView {
    pub fn new(persist_path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let locale = current_locale(cx);
        let app_ctx = cx.try_global::<DesktopAppContext>().cloned();
        let facade = app_ctx.as_ref().and_then(|c| c.facade());
        let local_state = cx.try_global::<LocalUiState>().cloned().unwrap_or_default();
        let store = facade.as_ref().and_then(practice_store).or_else(|| {
            app_ctx
                .as_ref()
                .and_then(|ctx| PracticeStore::configured(&ctx.bootstrap))
        });
        let pending_queue = PendingSimilarPracticeQueue::load_from_local_state(&local_state, store);

        let preview_board = cx.new(|cx| themed_board("similar-positions-preview-board", cx));
        let chart = cx.new(SimilarPracticeChartView::new);
        let splitter = PreviewSplitterState::new(persist_path.clone(), cx);
        let paste_id_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(I18n::t(
                locale,
                "position-browser",
                "similarPastePlaceholder",
            ))
        });
        let paste_sub = cx.subscribe_in(
            &paste_id_input,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.search_by_pasted_id(cx);
                }
            },
        );

        Self {
            facade,
            persist_path,
            visible: false,
            history_loaded: false,
            dirty: false,
            table_focus: cx.focus_handle(),
            source: None,
            filters: SimilarSearchFilters::default(),
            hits: Vec::new(),
            page: 1,
            selected_id: None,
            loading: false,
            search_error: None,
            search_task: None,
            preview_board,
            preview_show_target: false,
            preview_bookmarked: None,
            bookmark_busy: false,
            bookmark_read: None,
            splitter,
            paste_id_input,
            paste_id_error: None,
            paste_lookup_task: None,
            history: Vec::new(),
            history_next_cursor: None,
            loading_history: false,
            history_error: None,
            history_task: None,
            chart,
            pending_queue,
            flushing_pending: false,
            pending_retry_error: None,
            _subscriptions: vec![paste_sub],
        }
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        if visible {
            self.splitter.reload(cx);
            if self.facade.is_none() {
                self.facade = cx
                    .try_global::<DesktopAppContext>()
                    .and_then(|c| c.facade());
                if let Some(facade) = &self.facade {
                    self.pending_queue = PendingSimilarPracticeQueue::load_from_local_state(
                        cx.global::<LocalUiState>(),
                        practice_store(facade),
                    );
                }
            }
            if (!self.history_loaded || self.dirty) && self.facade.is_some() {
                let was_dirty = self.dirty;
                self.history_loaded = true;
                self.dirty = false;
                self.flush_pending_saves(cx);
                self.load_history(None, cx);
                if was_dirty && self.source.is_some() {
                    self.run_search(cx);
                }
            }
        }
        cx.notify();
    }

    pub fn mark_dirty_or_refresh(&mut self, cx: &mut Context<Self>) {
        if self.visible && self.facade.is_some() {
            self.dirty = false;
            self.load_history(None, cx);
            if self.source.is_some() {
                self.run_search(cx);
            }
        } else {
            self.dirty = true;
        }
    }

    pub fn reload_preview_width(&mut self, cx: &mut Context<Self>) {
        self.splitter.reload(cx);
        cx.notify();
    }

    /// Focuses the cold-open Position ID input or the Similar results table (`⌘F`)
    /// without switching away from Similar Positions.
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.source.is_none() {
            self.paste_id_input
                .update(cx, |input, cx| input.focus(window, cx));
        } else {
            window.focus(&self.table_focus, cx);
        }
    }

    pub fn toggle_preview_bookmark_shortcut(&mut self, cx: &mut Context<Self>) {
        self.toggle_preview_bookmark(cx);
    }

    fn search_by_pasted_id(&mut self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let raw = self.paste_id_input.read(cx).value().trim().to_owned();
        let pid = raw.split(':').next().unwrap_or("").trim().to_owned();
        if pid.len() != 14 {
            self.paste_id_error =
                Some(I18n::t(locale, "position-browser", "similarInvalidId").into());
            cx.notify();
            return;
        }
        let Some(facade) = self.facade.clone() else {
            return;
        };
        self.paste_id_error = None;
        let filters = neondojo::position_browser::PositionFilterDefinition {
            position_id: Some(pid.clone()),
            ..Default::default()
        };
        let Some(task) = spawn_facade_read(cx, move || async move {
            facade
                .search_saved_positions(filters, None, Some(1), Some(1))
                .await
        }) else {
            return;
        };
        self.paste_lookup_task = Some(cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |v, cx| {
                v.paste_lookup_task = None;
                let locale = current_locale(cx);
                match res {
                    Ok(Ok(page)) => {
                        if let Some(hit) = page.items.into_iter().next() {
                            v.set_source(hit.position, hit.display_name, cx);
                        } else {
                            v.paste_id_error =
                                Some(I18n::t(locale, "position-browser", "noFilterResults").into());
                        }
                    }
                    Ok(Err(err)) => {
                        v.paste_id_error = Some(format_domain_error(locale, &err).into());
                    }
                    Err(_) => {
                        v.paste_id_error =
                            Some(I18n::t(locale, "app", "error.invalidResponse").into());
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Sets the target checker occurrence and immediately runs a pip-distance search.
    pub fn set_source(&mut self, position: Position, match_name: String, cx: &mut Context<Self>) {
        self.source = Some((position, match_name));
        self.page = 1;
        self.selected_id = None;
        self.hits.clear();
        self.search_error = None;
        self.run_search(cx);
        cx.notify();
    }

    /// Test & inspection accessors.
    pub fn filters(&self) -> SimilarSearchFilters {
        self.filters
    }

    pub fn pending_queue(&self) -> &PendingSimilarPracticeQueue {
        &self.pending_queue
    }

    pub fn chart(&self) -> &Entity<SimilarPracticeChartView> {
        &self.chart
    }

    pub fn set_hits_for_test(&mut self, hits: Vec<SimilarHit>, cx: &mut Context<Self>) {
        self.selected_id = hits.first().map(|h| h.position.id);
        self.hits = hits;
        self.sync_preview_board(cx);
        cx.notify();
    }

    pub fn set_history_for_test(
        &mut self,
        items: Vec<SimilarPracticeSummary>,
        cx: &mut Context<Self>,
    ) {
        let chart_items: Vec<SimilarPracticeSummary> =
            items.iter().map(clone_practice_summary).collect();
        self.history = items;
        self.chart.update(cx, |c, cx| c.set_items(chart_items, cx));
        cx.notify();
    }

    pub fn enqueue_pending_summary(
        &mut self,
        payload: PendingPracticeSummaryPayload,
        cx: &mut Context<Self>,
    ) {
        let mut state = cx.try_global::<LocalUiState>().cloned().unwrap_or_default();
        let _ = self
            .pending_queue
            .enqueue(payload, &mut state, self.persist_path.as_deref());
        cx.set_global(state);
        cx.notify();
    }

    pub fn remove_pending_summary(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let mut state = cx.try_global::<LocalUiState>().cloned().unwrap_or_default();
        let _ = self
            .pending_queue
            .remove(id, &mut state, self.persist_path.as_deref());
        cx.set_global(state);
        cx.notify();
    }

    fn filters_changed(&mut self, cx: &mut Context<Self>) {
        self.page = 1;
        self.run_search(cx);
        cx.notify();
    }

    pub fn run_search(&mut self, cx: &mut Context<Self>) {
        let Some((source_pos, _)) = &self.source else {
            return;
        };
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let source_id = source_pos.id;
        let query = self.filters.to_query();
        self.loading = true;
        self.search_error = None;

        let Some(task) = spawn_facade_read(cx, move || async move {
            facade.find_similar_positions(source_id, query).await
        }) else {
            self.loading = false;
            return;
        };
        self.search_task = Some(cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |v, cx| {
                v.loading = false;
                let locale = current_locale(cx);
                let result = match res {
                    Ok(res) => res.map_err(|err| format_domain_error(locale, &err)),
                    Err(_) => Err(I18n::t(locale, "app", "error.invalidResponse").to_string()),
                };
                match result {
                    Ok(resp) => v.hits = resp.items,
                    Err(message) => {
                        v.hits.clear();
                        v.search_error = Some(message.into());
                    }
                }
                v.page = 1;
                v.selected_id = v.hits.first().map(|h| h.position.id);
                v.sync_preview_board(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn load_history(&mut self, before: Option<Uuid>, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        self.loading_history = true;
        self.history_error = None;
        let append = before.is_some();
        let Some(task) = spawn_facade_read(cx, move || async move {
            facade.list_similar_practice_history(before).await
        }) else {
            self.loading_history = false;
            return;
        };
        self.history_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |v, cx| {
                v.loading_history = false;
                match format_facade_task_result(current_locale(cx), result) {
                    Ok(page) => {
                        if append {
                            let existing: HashSet<Uuid> = v.history.iter().map(|i| i.id).collect();
                            for item in page.items {
                                if !existing.contains(&item.id) {
                                    v.history.push(item);
                                }
                            }
                        } else {
                            v.history = page.items;
                        }
                        v.history_next_cursor = page.next_cursor;
                        let chart_items: Vec<SimilarPracticeSummary> =
                            v.history.iter().map(clone_practice_summary).collect();
                        v.chart.update(cx, |c, cx| c.set_items(chart_items, cx));
                    }
                    Err(err) => {
                        v.history_error = Some((err.into(), before));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Flushes all persisted pending practice summaries in
    /// `LocalUiState::study.pending_similar_practice` to the backend.
    pub fn flush_pending_saves(&mut self, cx: &mut Context<Self>) {
        if self.flushing_pending || self.pending_queue.entries.is_empty() {
            return;
        }
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let items = self.pending_queue.entries.clone();
        self.flushing_pending = true;
        self.pending_retry_error = None;

        let Some(task) = spawn_facade_write(cx, move || save_pending(facade, items)) else {
            self.flushing_pending = false;
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let result = task.await;
            let _ = weak.update(cx, |v, cx| v.finish_flush(result, cx));
        })
        .detach();
        cx.notify();
    }

    /// Ends a pending-summary flush. A failed task keeps every summary queued
    /// and shows its error, so **Retry** stays available.
    fn finish_flush(
        &mut self,
        result: Result<(Vec<Uuid>, Option<DomainError>), tokio::task::JoinError>,
        cx: &mut Context<Self>,
    ) {
        self.flushing_pending = false;
        let (succeeded, error) = match result {
            Ok((succeeded, first_error)) => (
                succeeded,
                first_error.map(|err| format_domain_error(current_locale(cx), &err)),
            ),
            Err(err) => (Vec::new(), Some(err.to_string())),
        };
        let any_saved = !succeeded.is_empty();
        for id in succeeded {
            self.remove_pending_summary(id, cx);
        }
        if let Some(error) = error {
            self.pending_retry_error = Some(error.into());
        }
        if any_saved {
            self.load_history(None, cx);
        }
        cx.notify();
    }

    fn active_preview(&self) -> Option<&SimilarHit> {
        self.selected_id
            .and_then(|id| self.hits.iter().find(|h| h.position.id == id))
            .or_else(|| self.hits.first())
    }

    fn sync_preview_board(&mut self, cx: &mut Context<Self>) {
        self.bookmark_read = None;
        self.preview_bookmarked = None;
        let hit_for_bm = self.active_preview().map(|h| h.position.id);
        let board_data = if self.preview_show_target {
            self.source.as_ref().map(|(pos, name)| {
                (
                    position_to_board_position(pos, false),
                    name.clone(),
                    String::new(),
                )
            })
        } else {
            self.active_preview().map(|hit| {
                (
                    position_to_board_position(&hit.position, false),
                    hit.white.clone(),
                    hit.black.clone(),
                )
            })
        };
        if let Some((bp, white, black)) = board_data {
            self.preview_board.update(cx, |bv, cx| {
                bv.set_show_pip_counts(true, cx);
                bv.set_position(bp, cx);
                bv.set_players(white, black, cx);
            });
        }
        if let Some(pos_id) = hit_for_bm {
            self.load_preview_bookmark_state(pos_id, cx);
        }
    }

    fn load_preview_bookmark_state(&mut self, pos_id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let Some(task) = spawn_facade_read(cx, move || async move {
            facade.get_position_bookmark(pos_id).await
        }) else {
            return;
        };
        self.bookmark_read = Some(cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |view, cx| {
                view.bookmark_read = None;
                if view
                    .active_preview()
                    .is_some_and(|h| h.position.id == pos_id)
                {
                    view.preview_bookmarked = result.ok().and_then(Result::ok).map(|b| b.saved);
                }
                cx.notify();
            });
        }));
    }

    fn toggle_preview_bookmark(&mut self, cx: &mut Context<Self>) {
        let Some(pos_id) = self.active_preview().map(|h| h.position.id) else {
            return;
        };
        if self.bookmark_busy {
            return;
        }
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let currently_saved = self.preview_bookmarked.unwrap_or(false);
        self.bookmark_busy = true;
        let Some(task) = spawn_facade_write(cx, move || async move {
            if currently_saved {
                facade.unbookmark_position(pos_id).await.map(|()| false)
            } else {
                facade.bookmark_position(pos_id).await.map(|_| true)
            }
        }) else {
            self.bookmark_busy = false;
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let res = task.await;
            let _ = weak.update(cx, |v, cx| {
                v.bookmark_busy = false;
                if v.active_preview().is_some_and(|h| h.position.id == pos_id) {
                    v.preview_bookmarked = res.ok().and_then(Result::ok);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn open_add_to_deck_dialog(
        &mut self,
        hit: &SimilarHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = current_locale(cx);
        let busy = ModalBusyLock::new_entity(false, cx);
        let facade = self.facade.clone();
        let mut names = std::collections::HashMap::new();
        names.insert(hit.position.id, hit.match_name.clone());
        let dialog = cx.new(|cx| {
            PositionDeckTransferDialog::new(
                facade,
                vec![hit.position.id],
                names,
                busy.clone(),
                None,
                window,
                cx,
            )
        });
        let body = dialog.clone();
        open_library_dialog(
            window,
            cx,
            I18n::t(locale, "position-browser", "addToDeck"),
            busy,
            move |_, _| body.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        );
    }

    fn handle_table_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hits.is_empty() {
            return;
        }
        let current = self
            .active_preview()
            .and_then(|cur| {
                self.hits
                    .iter()
                    .position(|h| h.position.id == cur.position.id)
            })
            .unwrap_or(0);
        match event.keystroke.key.as_str() {
            "up" | "k" => {
                let next = current.saturating_sub(1);
                self.selected_id = Some(self.hits[next].position.id);
                self.sync_preview_board(cx);
                cx.stop_propagation();
                cx.notify();
            }
            "down" | "j" => {
                let next = (current + 1).min(self.hits.len() - 1);
                self.selected_id = Some(self.hits[next].position.id);
                self.sync_preview_board(cx);
                cx.stop_propagation();
                cx.notify();
            }
            "home" => {
                self.selected_id = Some(self.hits[0].position.id);
                self.sync_preview_board(cx);
                cx.stop_propagation();
                cx.notify();
            }
            "end" => {
                let last = self.hits.len() - 1;
                self.selected_id = Some(self.hits[last].position.id);
                self.sync_preview_board(cx);
                cx.stop_propagation();
                cx.notify();
            }
            "enter" => {
                if let Some(hit) = self.hits.get(current).map(clone_similar_hit) {
                    self.open_hit_in_analysis(&hit, cx);
                    cx.stop_propagation();
                }
            }
            _ => {}
        }
    }

    fn open_hit_in_analysis(&self, hit: &SimilarHit, cx: &mut Context<Self>) {
        cx.emit(SimilarPositionsEvent::Workspace(Box::new(
            WorkspaceEvent::OpenMatchInAnalysis {
                match_id: hit.position.match_uuid,
                game_no: Some(hit.position.game_no),
                position_id: Some(hit.position.id),
                decision_no: None,
            },
        )));
    }

    fn open_practice_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hits.is_empty() {
            return;
        }
        let locale = current_locale(cx);
        let busy = ModalBusyLock::new_entity(false, cx);
        let parent = cx.entity();
        let facade = self.facade.clone();
        let hits: Vec<SimilarHit> = self.hits.iter().map(clone_similar_hit).collect();
        let dialog = cx.new(|cx| {
            SimilarPracticeSessionView::new(facade, hits, parent, busy.clone(), window, cx)
        });
        let body = dialog.clone();
        let cfg = ModalConfig::new(I18n::t(locale, "position-browser", "practiceSimilar"))
            .size(ModalSize::ExtraWide)
            .busy_lock(busy);
        open_modal_dialog(
            window,
            cx,
            cfg,
            move |_, _| body.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
            None,
        );
    }

    fn render_history_section(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pb = |k: &'static str| I18n::t(locale, "position-browser", k);
        let ent = cx.entity();

        let mut section = div()
            .id("similar-practice-history-section")
            .test_support()
            .v_flex()
            .gap(px(10.0))
            .pt(px(12.0))
            .border_t_1()
            .border_color(p.border)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_subject()
                            .text_color(p.text)
                            .child(pb("practiceHistory")),
                    )
                    .when(!self.pending_queue.entries.is_empty(), |this| {
                        let ent_fl = ent.clone();
                        this.child(
                            ActionButton::new("similar-pending-retry-btn")
                                .icon(ActionIconName::Refresh)
                                .label(format!(
                                    "{} ({})",
                                    pb("practiceRetrySave"),
                                    self.pending_queue.entries.len()
                                ))
                                .disabled(self.flushing_pending)
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    ent_fl.update(cx, |v, cx| v.flush_pending_saves(cx));
                                }),
                        )
                    }),
            );

        if let Some(err) = self.pending_retry_error.clone() {
            let ent_r = ent.clone();
            section = section.child(
                StatusBanner::new(
                    "similar-pending-save-error",
                    BannerKind::Warning,
                    format!("{} {err}", pb("practiceSaveFailed")),
                )
                .palette(p)
                .on_retry(pb("practiceRetrySave"), move |_, _, cx| {
                    ent_r.update(cx, |v, cx| v.flush_pending_saves(cx));
                }),
            );
        }

        if let Some((err, before)) = self.history_error.clone() {
            let ent_h = ent.clone();
            section = section.child(
                StatusBanner::new("similar-history-error", BannerKind::Error, err)
                    .palette(p)
                    .on_retry(I18n::t(locale, "study", "retry"), move |_, _, cx| {
                        ent_h.update(cx, |v, cx| v.load_history(before, cx));
                    }),
            );
        }

        if self.history.is_empty() && !self.loading_history && self.history_error.is_none() {
            section = section.child(
                div()
                    .text_body()
                    .text_color(p.muted)
                    .child(pb("practiceHistoryEmpty")),
            );
        } else {
            section = section.child(self.chart.clone());

            let layout = table::Layout::new("similar-history-table", cx);
            let columns = layout.columns([
                (Fixed(180.), pb("practiceCompletedAt")),
                (Fixed(90.), pb("similarType")),
                (Fixed(110.), pb("practiceScoredMoves")),
                (Fixed(90.), pb("similarMissed")),
                (Fill(85.), pb("practiceAverageLoss")),
            ]);
            let cell = table::cells(&columns);
            let mut hist_table = table::sized(
                "similar-history-table",
                p,
                columns.map(|(width, _)| width),
                6.,
            )
            .accessibility_label(pb("practiceHistory"))
            .row_count(self.history.len() + 1)
            .column_count(columns.len())
            .child(layout.aligned_text_header(
                "similar-history-head",
                p,
                &columns,
                |i| i == 4,
            ));
            let rounds = layout.sorted(&self.history, |round, col| match col {
                0 => table::SortKey::number(round.completed_at.timestamp_millis() as f64),
                1 => table::SortKey::number(i32::from(round.is_retry)),
                2 => table::SortKey::number(round.scored_moves),
                3 => table::SortKey::number(round.missed_moves),
                4 => table::SortKey::number(round.average_equity_loss),
                _ => table::SortKey::Missing,
            });
            for (row_index, round) in rounds.into_iter().enumerate() {
                let kind_lbl = pb(if round.is_retry {
                    "practiceRoundRetry"
                } else {
                    "practiceRoundInitial"
                });
                hist_table = hist_table.child(
                    table::row(
                        SharedString::from(format!("similar-history-row-{}", round.id)),
                        row_index + 2,
                        p,
                    )
                    .tabular_nums()
                    .text_color(p.text)
                    .child(cell(1).child(format_datetime_medium_local(locale, round.completed_at)))
                    .child(
                        cell(2)
                            .text_color(if round.is_retry {
                                p.warning_text
                            } else {
                                p.accent
                            })
                            .child(kind_lbl),
                    )
                    .child(cell(3).child(format!(
                        "{} / {}",
                        format_int(locale, i64::from(round.scored_moves)),
                        format_int(locale, i64::from(round.total_positions))
                    )))
                    .child(cell(4).child(format_int(locale, i64::from(round.missed_moves))))
                    .child(
                        cell(5)
                            .text_right()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format_decimal(locale, round.average_equity_loss, 3, 6)),
                    ),
                );
            }
            section = section.child(table::scroll("similar-history-scroll", hist_table));

            if let Some(cursor) = self.history_next_cursor {
                let ent_more = ent.clone();
                section = section.child(
                    div().h_flex().justify_center().child(
                        ActionButton::new("similar-history-load-older")
                            .icon(ActionIconName::Refresh)
                            .label(pb("practiceLoadOlder"))
                            .disabled(self.loading_history)
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent_more.update(cx, |v, cx| v.load_history(Some(cursor), cx));
                            }),
                    ),
                );
            }
        }

        section
    }
}

impl Render for SimilarPositionsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let pb = |k: &'static str| I18n::t(locale, "position-browser", k);
        let ds = |k: &'static str| I18n::t(locale, "decision-search", k);
        let ent = cx.entity();

        let mut root = div()
            .id("similar-positions-workspace")
            .test_support()
            .v_flex()
            .gap(px(10.0))
            .size_full()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .on_mouse_move(cx.listener(|v, ev: &MouseMoveEvent, _, cx| {
                if v.splitter.on_mouse_move(ev, cx) {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _: &MouseUpEvent, _, cx| {
                    if v.splitter.on_mouse_up(cx) {
                        cx.notify();
                    }
                }),
            );

        let Some((source_pos, match_name)) = self.source.clone() else {
            let ent_back = ent.clone();
            let ent_paste = ent.clone();
            return root
                .child(
                    div()
                        .v_flex()
                        .gap(px(10.0))
                        .child(
                            EmptyState::new("similar-no-source", pb("similar"), pb("previewHint"))
                                .icon(ActionIconName::Similar)
                                .action(
                                    ActionButton::new("similar-go-saved")
                                        .icon(ActionIconName::Back)
                                        .label(pb("backToSaved"))
                                        .primary()
                                        .palette(p)
                                        .on_click(move |_, _, cx| {
                                            ent_back.update(cx, |_, cx| {
                                                cx.emit(SimilarPositionsEvent::BackToSaved);
                                            });
                                        }),
                                )
                                .palette(p),
                        )
                        .child(
                            div()
                                .id("similar-cold-open-paste")
                                .h_flex()
                                .flex_wrap()
                                .items_center()
                                .justify_center()
                                .gap(px(8.0))
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(p.border)
                                .bg(p.surface)
                                .child(
                                    div()
                                        .text_label()
                                        .text_color(p.muted)
                                        .child(pb("similarPasteId")),
                                )
                                .child(div().w(px(220.0)).child(
                                    Input::new(&self.paste_id_input).id("similar-paste-id-input"),
                                ))
                                .child(
                                    ActionButton::new("similar-paste-search-btn")
                                        .icon(ActionIconName::Search)
                                        .label(pb("similarLoadId"))
                                        .disabled(self.paste_lookup_task.is_some())
                                        .palette(p)
                                        .on_click(move |_, _, cx| {
                                            ent_paste.update(cx, |v, cx| v.search_by_pasted_id(cx));
                                        }),
                                ),
                        )
                        .when_some(self.paste_id_error.clone(), |el, err| {
                            el.child(
                                StatusBanner::new("similar-paste-error", BannerKind::Error, err)
                                    .palette(p),
                            )
                        }),
                )
                .child(self.render_history_section(p, locale, cx));
        };

        let source_ctx = decode_match_context(&source_pos.gnubg_match_id);
        let same_score_label = pb(if source_ctx.length > 0 {
            "sameMatchScore"
        } else {
            "sameMoneyGame"
        });

        // Header + 4 filter toggles + Practice results button
        let controls = div()
            .v_flex()
            .gap(px(8.0))
            .p(px(10.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .v_flex()
                            .gap(px(2.0))
                            .child(div().text_panel().text_color(p.text).child(pb("similar")))
                            .child(div().text_meta().text_color(p.muted).child(format!(
                                "{match_name} · {} {} · {} {}",
                                pb("gameNumber"),
                                source_pos.game_no,
                                pb("moveNumber"),
                                source_pos.ply
                            ))),
                    )
                    .child(
                        ActionButton::new("similar-back-saved-btn")
                            .icon(ActionIconName::Back)
                            .label(pb("backToSaved"))
                            .palette(p)
                            .on_click({
                                let ent_b = ent.clone();
                                move |_, _, cx| {
                                    ent_b.update(cx, |_, cx| {
                                        cx.emit(SimilarPositionsEvent::BackToSaved);
                                    });
                                }
                            }),
                    ),
            )
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        Checkbox::new("similar-toggle-same-dice")
                            .label(pb("sameDice"))
                            .checked(self.filters.same_dice)
                            .on_change(cx.listener(|view, &checked, _, cx| {
                                view.filters.same_dice = checked;
                                view.filters_changed(cx);
                            })),
                    )
                    .child(
                        Checkbox::new("similar-toggle-same-score")
                            .label(same_score_label)
                            .checked(self.filters.same_score)
                            .on_change(cx.listener(|view, &checked, _, cx| {
                                view.filters.same_score = checked;
                                view.filters_changed(cx);
                            })),
                    )
                    .child(
                        Checkbox::new("similar-toggle-same-cube")
                            .label(pb("sameCube"))
                            .checked(self.filters.same_cube)
                            .on_change(cx.listener(|view, &checked, _, cx| {
                                view.filters.same_cube = checked;
                                view.filters_changed(cx);
                            })),
                    )
                    .child(
                        Checkbox::new("similar-toggle-current-match")
                            .label(pb("includeCurrentMatch"))
                            .checked(self.filters.include_current_match)
                            .on_change(cx.listener(|view, &checked, _, cx| {
                                view.filters.include_current_match = checked;
                                view.filters_changed(cx);
                            })),
                    )
                    .child({
                        let ent_p = ent.clone();
                        ActionButton::new("similar-practice-results-btn")
                            .icon(ActionIconName::Cards)
                            .label(pb("practiceResults"))
                            .primary()
                            .disabled(self.hits.is_empty())
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_p.update(cx, |v, cx| v.open_practice_modal(window, cx));
                            })
                    }),
            );

        root = root.child(controls);

        if let Some(err) = self.search_error.clone() {
            let ent_r = ent.clone();
            root = root.child(
                StatusBanner::new("similar-search-error", BannerKind::Error, err)
                    .palette(p)
                    .on_retry(pb("retrySimilar"), move |_, _, cx| {
                        ent_r.update(cx, |v, cx| v.run_search(cx));
                    }),
            );
        }

        if self.loading {
            root = root.child(div().text_body().text_color(p.muted).child(pb("loading")));
        } else if self.hits.is_empty() && self.search_error.is_none() {
            let ent = ent.clone();
            let broadest = SimilarSearchFilters {
                include_current_match: true,
                ..SimilarSearchFilters::default()
            };
            let can_broaden = self.filters != broadest;
            root = root.child(
                EmptyState::new("similar-empty", pb("similar"), pb("similarEmpty"))
                    .icon(ActionIconName::Similar)
                    .action(
                        ActionButton::new("similar-empty-next")
                            .label(pb(if can_broaden {
                                "broadenSearch"
                            } else {
                                "chooseAnotherPosition"
                            }))
                            .tab_stop()
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent.update(cx, |v, cx| {
                                    if can_broaden {
                                        v.filters = broadest;
                                        v.run_search(cx);
                                        cx.notify();
                                    } else {
                                        cx.emit(SimilarPositionsEvent::BackToSaved);
                                    }
                                })
                            }),
                    )
                    .palette(p),
            );
        } else if !self.hits.is_empty() {
            let last_page = self.hits.len().div_ceil(SIMILAR_PAGE_SIZE).max(1);
            let page = self.page.clamp(1, last_page);
            let start = (page - 1) * SIMILAR_PAGE_SIZE;
            let active_id = self.active_preview().map(|h| h.position.id);

            let layout = table::Layout::new("similar-results-table", cx);
            let columns = layout.columns([
                (Fill(170.), pb("groupMatch")),
                (Fixed(110.), pb("player")),
                (Fixed(56.), pb("gameNumber")),
                (Fixed(56.), pb("moveNumber")),
                (Fixed(110.), ds("score")),
                (Fixed(90.), ds("cube")),
                (Fixed(100.), ds("played")),
                (Fixed(76.), ds("loss")),
                (Fixed(80.), pb("checkerDistance")),
            ]);
            let sorted = layout.sorted(&self.hits, |hit, col| {
                use table::SortKey as Key;
                match col {
                    0 => Key::text(&hit.match_name),
                    1 => Key::text(if hit.position.player == 0 {
                        &hit.white
                    } else {
                        &hit.black
                    }),
                    2 => Key::number(hit.position.game_no),
                    3 => Key::number(hit.position.ply),
                    4 => {
                        let context = decode_match_context(&hit.position.gnubg_match_id);
                        let own = usize::from(hit.position.player != 0);
                        if context.length > 0 {
                            Key::Pair(
                                context.length - context.scores[own],
                                context.length - context.scores[1 - own],
                            )
                        } else {
                            Key::Missing
                        }
                    }
                    5 => Key::number(decode_match_context(&hit.position.gnubg_match_id).cube),
                    6 => Key::text(&hit.position.notation),
                    7 => Key::optional(hit.equity_loss),
                    8 => Key::number(hit.distance),
                    _ => Key::Missing,
                }
            });
            let page_rows = &sorted[start..(start + SIMILAR_PAGE_SIZE).min(sorted.len())];
            let header = layout
                .aligned_text_header("similar-results-head", p, &columns, |i| {
                    i + 1 == columns.len()
                })
                .gap_0();
            let results =
                table::sized(
                    "similar-results-table",
                    p,
                    columns.map(|(width, _)| width),
                    0.,
                )
                .accessibility_label(pb("similar"))
                .row_count(page_rows.len() + 1)
                .column_count(columns.len())
                .child(header)
                .children(page_rows.iter().enumerate().map(|(row_index, hit)| {
                    let hit_id = hit.position.id;
                    let is_active = active_id == Some(hit_id);
                    let ent_sel = ent.clone();
                    let ctx = decode_match_context(&hit.position.gnubg_match_id);
                    let score_txt = if ctx.length > 0 {
                        let own = usize::try_from(hit.position.player).unwrap_or(0).min(1);
                        I18n::format(
                            locale,
                            "decision-search",
                            "scoreAway",
                            &[
                                ("own", Param::from(i64::from(ctx.length - ctx.scores[own]))),
                                (
                                    "opponent",
                                    Param::from(i64::from(ctx.length - ctx.scores[1 - own])),
                                ),
                            ],
                        )
                    } else {
                        I18n::t(locale, "app", "common.moneyGame").to_string()
                    };
                    let cube_txt = match ctx.owner {
                        None => ctx.cube.to_string(),
                        Some(0) => format!("{} · {}", ctx.cube, hit.white),
                        Some(_) => format!("{} · {}", ctx.cube, hit.black),
                    };
                    let player_name = if hit.position.player == 0 {
                        &hit.white
                    } else {
                        &hit.black
                    };
                    let played = if hit.position.notation.trim().is_empty() {
                        "—".into()
                    } else {
                        localize_decision(locale, &hit.position.notation)
                    };
                    let loss = hit
                        .equity_loss
                        .map(|v| format_decimal(locale, v, 3, 3))
                        .unwrap_or_else(|| "—".into());

                    let values = [
                        hit.match_name.clone(),
                        player_name.clone(),
                        format_int(locale, i64::from(hit.position.game_no)),
                        format_int(locale, i64::from(hit.position.ply)),
                        score_txt,
                        cube_txt,
                        played,
                        loss,
                        format_int(locale, i64::from(hit.distance)),
                    ];
                    let hit_dbl = clone_similar_hit(hit);
                    table::activatable(
                        table::row(
                            SharedString::from(format!("similar-row-{hit_id}")),
                            row_index + 2,
                            p,
                        ),
                        p,
                    )
                    .gap_0()
                    .aria_selected(is_active)
                    .bg(if is_active { p.selected } else { p.surface })
                    .tabular_nums()
                    .text_color(p.text)
                    .cursor_pointer()
                    .hover(move |s| s.bg(if is_active { p.selected } else { p.surface_alt }))
                    .on_click(move |event, window, cx| {
                        ent_sel.update(cx, |v, cx| {
                            window.focus(&v.table_focus, cx);
                            v.selected_id = Some(hit_id);
                            v.sync_preview_board(cx);
                            if event.click_count() >= 2 {
                                v.open_hit_in_analysis(&hit_dbl, cx);
                            }
                            cx.notify();
                        });
                    })
                    .children(columns.iter().zip(values).enumerate().map(
                        |(i, ((width, _), value))| {
                            let value = SharedString::from(value);
                            width
                                .apply(table::cell(i + 1))
                                .truncate()
                                .when(i + 1 == columns.len(), |cell| {
                                    cell.text_right().font_weight(FontWeight::SEMIBOLD)
                                })
                                .aria_label(value.clone())
                                .child(value)
                        },
                    ))
                }));
            let mut table = div()
                .id("similar-results-focus")
                .v_flex()
                .flex_1()
                .min_w(px(0.0))
                .gap(px(8.0))
                .track_focus(&self.table_focus.clone().tab_stop(true))
                .tab_index(0)
                .on_key_down(cx.listener(Self::handle_table_key_down))
                .child(table::scroll("similar-results-table-scroll", results));

            let ent_pg = ent.clone();
            table = table.child(
                div().h_flex().justify_end().child(
                    NumberedSearchPagination::new("similar-results-pagination", page, last_page)
                        .palette(p)
                        .on_select(move |target, _, cx| {
                            ent_pg.update(cx, |v, cx| {
                                v.page = target;
                                cx.notify();
                            });
                        }),
                ),
            );

            let preview_w = px(self.splitter.width);
            let preview_pane = self.active_preview().map(clone_similar_hit).map(|prev| {
                let ctx = decode_match_context(&prev.position.gnubg_match_id);
                let match_ctx_str = if ctx.length > 0 {
                    I18n::format(
                        locale,
                        "app",
                        "app.matchLength",
                        &[("count", Param::from(i64::from(ctx.length)))],
                    )
                } else {
                    format!(
                        "{} · {} {}",
                        I18n::t(locale, "app", "common.moneyGame"),
                        pb("jacoby"),
                        if ctx.jacoby { "✓" } else { "✗" }
                    )
                };
                let prev_open = clone_similar_hit(&prev);
                let prev_deck = clone_similar_hit(&prev);
                let ent_open = ent.clone();
                let ent_deck = ent.clone();
                let ent_bm = ent.clone();
                let ent_toggle = ent.clone();
                let is_saved = self.preview_bookmarked.unwrap_or(false);
                // Unified inspector order: Header -> Board (+ Hit/Target toggle) -> Compact single-row action bar -> Metrics
                div()
                    .id("similar-preview-pane")
                    .v_flex()
                    .gap(px(8.0))
                    .w(preview_w)
                    .flex_shrink_0()
                    .p(px(12.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .child(
                        div()
                            .v_flex()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_panel()
                                    .text_color(p.text)
                                    .truncate()
                                    .child(prev.match_name.clone()),
                            )
                            .child(div().text_meta().text_color(p.muted).child(format!(
                                "{match_ctx_str} · {}: {}",
                                pb("checkerDistance"),
                                format_int(locale, i64::from(prev.distance))
                            ))),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(264.0))
                            .child(self.preview_board.clone()),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                RadioGroup::horizontal("similar-preview-target-toggle")
                                    .selected_index(Some(usize::from(self.preview_show_target)))
                                    .child(pb("similarShowHit"))
                                    .child(pb("similarShowTarget"))
                                    .on_change(move |&idx, _, cx| {
                                        ent_toggle.update(cx, |v, cx| {
                                            v.preview_show_target = idx == 1;
                                            v.sync_preview_board(cx);
                                            cx.notify();
                                        });
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                ActionButton::new("similar-preview-open-analysis")
                                    .icon(ActionIconName::Analysis)
                                    .label(ds("openAnalysis"))
                                    .primary()
                                    .palette(p)
                                    .on_click(move |_, _, cx| {
                                        ent_open.update(cx, |v, cx| {
                                            v.open_hit_in_analysis(&prev_open, cx);
                                        });
                                    }),
                            )
                            .child(
                                ActionButton::new("similar-preview-bookmark")
                                    .icon(if is_saved {
                                        ActionIconName::Unbookmark
                                    } else {
                                        ActionIconName::Bookmark
                                    })
                                    .tooltip(I18n::t(
                                        locale,
                                        "position-bookmark",
                                        if is_saved { "remove" } else { "save" },
                                    ))
                                    .compact()
                                    .disabled(self.bookmark_busy || self.bookmark_read.is_some())
                                    .palette(p)
                                    .on_click(move |_, _, cx| {
                                        ent_bm.update(cx, |v, cx| v.toggle_preview_bookmark(cx));
                                    }),
                            )
                            .child(
                                ActionButton::new("similar-preview-add-deck")
                                    .icon(ActionIconName::Deck)
                                    .tooltip(pb("addToDeck"))
                                    .compact()
                                    .palette(p)
                                    .on_click(move |_, window, cx| {
                                        ent_deck.update(cx, |v, cx| {
                                            v.open_add_to_deck_dialog(&prev_deck, window, cx);
                                        });
                                    }),
                            ),
                    )
            });

            root = root.child(
                div()
                    .h_flex()
                    .items_stretch()
                    .gap(px(4.0))
                    .w_full()
                    .child(table)
                    .when(preview_pane.is_some(), |row| {
                        row.child(self.splitter.render_handle(
                            "similar-preview-splitter",
                            p,
                            locale,
                            |v| &mut v.splitter,
                            cx,
                        ))
                    })
                    .when_some(preview_pane, |this, pane| this.child(pane)),
            );
        }

        root.child(self.render_history_section(p, locale, cx))
    }
}

// ── Interactive Similar Position Practice Modal ──────────────────────────────

enum SimilarPracticeFeedback {
    Scored(CheckerPracticeScore),
    Revealed(CheckerPracticeAnswer),
}

struct SimilarPracticeSessionView {
    facade: Option<BackendFacade>,
    parent: Entity<SimilarPositionsView>,
    busy: ModalBusyLock,

    round_id: Uuid,
    is_retry: bool,
    items: Vec<SimilarHit>,
    index: usize,
    scored: Vec<(SimilarHit, f64)>,

    board: Entity<BoardView>,
    draft: Option<CheckerPracticeDraft>,
    feedback: Option<SimilarPracticeFeedback>,
    preview_choice: ArrowComparisonTarget,
    submitting_score: bool,
    submitting_reveal: bool,
    error: Option<SharedString>,

    saving_summary: bool,
    summary_saved: bool,
    summary_save_error: Option<(PendingPracticeSummaryPayload, SharedString)>,
    _board_sub: Subscription,
}

impl SimilarPracticeSessionView {
    fn new(
        facade: Option<BackendFacade>,
        items: Vec<SimilarHit>,
        parent: Entity<SimilarPositionsView>,
        busy: ModalBusyLock,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let board = cx.new(|cx| themed_board("similar-practice-board", cx));

        let board_sub = cx.subscribe_in(&board, window, |this, _, event: &BoardEvent, _, cx| {
            let locked = this.feedback.is_some() || this.submitting_score || this.submitting_reveal;
            if locked {
                return;
            }
            let Some(draft) = &mut this.draft else {
                return;
            };
            match *event {
                BoardEvent::PointClicked(pt) => {
                    if draft.click_point(pt, false) {
                        this.sync_board(cx);
                    }
                }
                BoardEvent::SourceHovered(src) => {
                    if draft.set_hover(src) {
                        this.sync_board(cx);
                    }
                }
                BoardEvent::DiceClicked => {
                    if draft.swap_dice(false) {
                        this.sync_board(cx);
                    }
                }
                BoardEvent::CubeClicked => {}
                BoardEvent::RightClicked => {
                    if draft.undo_step() {
                        this.sync_board(cx);
                    }
                }
            }
        });

        let mut view = Self {
            facade,
            parent,
            busy,
            round_id: Uuid::new_v4(),
            is_retry: false,
            items,
            index: 0,
            scored: Vec::new(),
            board,
            draft: None,
            feedback: None,
            preview_choice: ArrowComparisonTarget::BestPlay,
            submitting_score: false,
            submitting_reveal: false,
            error: None,
            saving_summary: false,
            summary_saved: false,
            summary_save_error: None,
            _board_sub: board_sub,
        };
        view.prepare_question(cx);
        view
    }

    fn current(&self) -> Option<&SimilarHit> {
        self.items.get(self.index)
    }

    fn start_retry_missed(&mut self, cx: &mut Context<Self>) {
        let missed: Vec<SimilarHit> = self
            .scored
            .iter()
            .filter(|(_, loss)| *loss > 0.0)
            .map(|(hit, _)| clone_similar_hit(hit))
            .collect();
        if missed.is_empty() {
            return;
        }
        self.round_id = Uuid::new_v4();
        self.is_retry = true;
        self.items = missed;
        self.index = 0;
        self.scored.clear();
        self.saving_summary = false;
        self.summary_saved = false;
        self.summary_save_error = None;
        self.prepare_question(cx);
    }

    fn prepare_question(&mut self, cx: &mut Context<Self>) {
        self.feedback = None;
        self.preview_choice = ArrowComparisonTarget::BestPlay;
        self.submitting_score = false;
        self.submitting_reveal = false;
        self.error = None;
        if let Some(hit) = self.current().map(clone_similar_hit) {
            self.draft = Some(CheckerPracticeDraft::from_position_in_locale(
                &hit.position,
                current_locale(cx),
            ));
            self.sync_board(cx);
        } else {
            self.draft = None;
        }
        cx.notify();
    }

    fn sync_board(&mut self, cx: &mut Context<Self>) {
        let Some(hit) = self.current().map(clone_similar_hit) else {
            return;
        };
        let Some(draft) = &self.draft else {
            return;
        };
        let loading = self.submitting_score || self.submitting_reveal;
        let (bp, interaction, preview, mode) = match &self.feedback {
            None => (
                draft.board_position(),
                Some(draft.interaction_state(loading)),
                None,
                BoardViewMode::Before,
            ),
            Some(fb) => {
                let preview = match (fb, self.preview_choice) {
                    (SimilarPracticeFeedback::Scored(_), ArrowComparisonTarget::YourMove) => {
                        draft.project_draft_preview()
                    }
                    (SimilarPracticeFeedback::Scored(s), ArrowComparisonTarget::BestPlay) => {
                        draft.project_notation_preview(&s.best)
                    }
                    (SimilarPracticeFeedback::Revealed(a), _) => {
                        draft.project_notation_preview(&a.best)
                    }
                };
                (
                    position_to_board_position(&hit.position, true),
                    None,
                    Some(preview),
                    BoardViewMode::Arrows,
                )
            }
        };

        let white = hit.white.clone();
        let black = hit.black.clone();
        self.board.update(cx, |bv, cx| {
            bv.set_position(bp, cx);
            bv.set_players(white, black, cx);
            bv.set_interaction(interaction, cx);
            bv.set_preview(preview, mode, cx);
        });
        cx.notify();
    }

    fn check_move(&mut self, cx: &mut Context<Self>) {
        let Some(hit) = self.current().map(clone_similar_hit) else {
            return;
        };
        let Some(draft) = &self.draft else {
            return;
        };
        let Some(facade) = self.facade.clone() else {
            return;
        };
        if self.submitting_score || self.submitting_reveal || !draft.can_submit() {
            return;
        }
        self.submitting_score = true;
        self.error = None;
        let pos_id = hit.position.id;
        let input = CheckerPracticeMove {
            steps: draft.play_steps(),
        };
        let req_index = self.index;
        let Some(task) = spawn_facade_write(cx, move || async move {
            facade.evaluate_similar_practice(pos_id, input).await
        }) else {
            self.submitting_score = false;
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let result = task.await;
            let _ = weak.update(cx, |v, cx| {
                if v.index != req_index {
                    return;
                }
                v.submitting_score = false;
                match format_facade_task_result(current_locale(cx), result) {
                    Ok(score) => {
                        v.feedback = Some(SimilarPracticeFeedback::Scored(score));
                        v.preview_choice = ArrowComparisonTarget::BestPlay;
                        v.sync_board(cx);
                    }
                    Err(err) => {
                        v.error = Some(err.into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn reveal_answer(&mut self, cx: &mut Context<Self>) {
        let Some(hit) = self.current().map(clone_similar_hit) else {
            return;
        };
        let Some(facade) = self.facade.clone() else {
            return;
        };
        if self.submitting_score || self.submitting_reveal {
            return;
        }
        self.submitting_reveal = true;
        self.error = None;
        let pos_id = hit.position.id;
        let req_index = self.index;
        let Some(task) = spawn_facade_read(cx, move || async move {
            facade.reveal_similar_practice_answer(pos_id).await
        }) else {
            self.submitting_reveal = false;
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let result = task.await;
            let _ = weak.update(cx, |v, cx| {
                if v.index != req_index {
                    return;
                }
                v.submitting_reveal = false;
                match format_facade_task_result(current_locale(cx), result) {
                    Ok(ans) => {
                        v.feedback = Some(SimilarPracticeFeedback::Revealed(ans));
                        v.preview_choice = ArrowComparisonTarget::BestPlay;
                        v.sync_board(cx);
                    }
                    Err(err) => {
                        v.error = Some(err.into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn advance(&mut self, cx: &mut Context<Self>) {
        let Some(hit) = self.current().map(clone_similar_hit) else {
            return;
        };
        if let Some(SimilarPracticeFeedback::Scored(score)) = &self.feedback {
            self.scored.push((hit, score.equity_loss));
        }
        self.index += 1;
        if self.index >= self.items.len() {
            self.draft = None;
            self.feedback = None;
            if !self.scored.is_empty() {
                let payload = PendingPracticeSummaryPayload {
                    id: self.round_id,
                    completed_at: Utc::now(),
                    total_positions: self.items.len() as i32,
                    losses: self.scored.iter().map(|(_, l)| *l).collect(),
                    is_retry: self.is_retry,
                };
                self.persist_summary(payload, cx);
            }
        } else {
            self.prepare_question(cx);
        }
        cx.notify();
    }

    fn persist_summary(&mut self, payload: PendingPracticeSummaryPayload, cx: &mut Context<Self>) {
        // Persist into LocalUiState::study.pending_similar_practice BEFORE network/DB write
        // so crashes or transient failures never drop a completed round.
        self.parent.update(cx, |parent, cx| {
            parent.enqueue_pending_summary(payload.clone(), cx);
        });
        let Some(facade) = self.facade.clone() else {
            return;
        };
        self.saving_summary = true;
        self.summary_save_error = None;
        self.busy.set_busy_cx(true, cx);
        let backend_input = payload.to_backend();
        let round_id = payload.id;
        let Some(task) = spawn_facade_write(cx, move || async move {
            facade.save_similar_practice_summary(backend_input).await
        }) else {
            self.saving_summary = false;
            self.busy.set_busy_cx(false, cx);
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let result = task.await;
            let _ = weak.update(cx, |v, cx| {
                v.finish_summary_save(payload, round_id, result, cx)
            });
        })
        .detach();
        cx.notify();
    }

    /// Ends a summary save. A failed task releases the dialog and offers the
    /// save again; the summary stays queued for the next flush.
    fn finish_summary_save<T>(
        &mut self,
        payload: PendingPracticeSummaryPayload,
        round_id: Uuid,
        result: Result<Result<T, DomainError>, tokio::task::JoinError>,
        cx: &mut Context<Self>,
    ) {
        self.saving_summary = false;
        self.busy.set_busy_cx(false, cx);
        let error = match result {
            Ok(Ok(_)) => None,
            Ok(Err(err)) => Some(format_domain_error(current_locale(cx), &err)),
            Err(err) => Some(err.to_string()),
        };
        match error {
            None => {
                self.summary_saved = true;
                self.summary_save_error = None;
                self.parent.update(cx, |parent, cx| {
                    parent.remove_pending_summary(round_id, cx);
                    parent.load_history(None, cx);
                });
            }
            Some(msg) => self.summary_save_error = Some((payload, msg.into())),
        }
        cx.notify();
    }
}

impl Render for SimilarPracticeSessionView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let pb = |k: &'static str| I18n::t(locale, "position-browser", k);
        let rm = |k: &'static str| I18n::t(locale, "recurring-mistakes", k);
        let ent = cx.entity();

        let Some(hit) = self.current().map(clone_similar_hit) else {
            let missed_count = self.scored.iter().filter(|(_, l)| *l > 0.0).count();
            let avg_loss = if self.scored.is_empty() {
                None
            } else {
                Some(self.scored.iter().map(|(_, l)| *l).sum::<f64>() / self.scored.len() as f64)
            };

            let mut done = div().v_flex().gap(px(12.0)).child(
                div()
                    .text_subject()
                    .text_color(p.text)
                    .child(rm("complete")),
            );

            if let Some(avg) = avg_loss {
                done = done
                    .child(
                        div()
                            .text_body()
                            .tabular_nums()
                            .text_color(p.text)
                            .child(format!(
                                "{}: {}",
                                pb("practiceAverageLoss"),
                                format_decimal(locale, avg, 3, 6)
                            )),
                    )
                    .child(
                        div()
                            .text_body()
                            .tabular_nums()
                            .text_color(p.text)
                            .child(format!(
                                "{}: {} / {}",
                                pb("practiceScoredMoves"),
                                format_int(locale, self.scored.len() as i64),
                                format_int(locale, self.items.len() as i64)
                            )),
                    );

                if let Some((payload, err)) = self.summary_save_error.clone() {
                    let ent_retry = ent.clone();
                    done = done.child(
                        StatusBanner::new(
                            "sim-prac-save-failed",
                            BannerKind::Error,
                            format!("{} {err}", pb("practiceSaveFailed")),
                        )
                        .palette(p)
                        .on_retry(
                            pb("practiceRetrySave"),
                            move |_, _, cx| {
                                ent_retry
                                    .update(cx, |v, cx| v.persist_summary(payload.clone(), cx));
                            },
                        ),
                    );
                } else if self.saving_summary {
                    done = done.child(
                        div()
                            .text_meta()
                            .text_color(p.muted)
                            .child(pb("practiceSavingSummary")),
                    );
                } else if self.summary_saved {
                    done = done.child(
                        StatusBanner::new(
                            "sim-prac-saved-ok",
                            BannerKind::Success,
                            pb("practiceSavedSummary"),
                        )
                        .palette(p),
                    );
                }
            } else {
                done = done.child(
                    div()
                        .text_body()
                        .text_color(p.muted)
                        .child(pb("practiceNoScores")),
                );
            }

            return done
                .child(
                    crate::ui::modal::dialog_footer_row(p)
                        .child(
                            ActionButton::new("sim-prac-close-done")
                                .icon(ActionIconName::Close)
                                .label(rm("close"))
                                .palette(p)
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .when(missed_count > 0, |this| {
                            let ent_retry = ent.clone();
                            this.child(
                                ActionButton::new("sim-prac-retry-missed")
                                    .icon(ActionIconName::Reset)
                                    .label(format!(
                                        "{} ({missed_count})",
                                        pb("practiceRetryMissed")
                                    ))
                                    .primary()
                                    .palette(p)
                                    .on_click(move |_, _, cx| {
                                        ent_retry.update(cx, |v, cx| v.start_retry_missed(cx));
                                    }),
                            )
                        }),
                )
                .into_any_element();
        };

        let loading = self.submitting_score || self.submitting_reveal;
        let can_undo = self
            .draft
            .as_ref()
            .is_some_and(CheckerPracticeDraft::can_undo);
        let can_submit = self
            .draft
            .as_ref()
            .is_some_and(CheckerPracticeDraft::can_submit);
        let forced_pass = self
            .draft
            .as_ref()
            .is_some_and(CheckerPracticeDraft::is_forced_pass);
        let is_last = self.index + 1 >= self.items.len();

        let mut root = div()
            .v_flex()
            .gap(px(12.0))
            .on_key_down(cx.listener(|this, event: &gpui_kit::KeyDownEvent, _, cx| {
                let stroke = &event.keystroke;
                if stroke.modifiers.platform || stroke.modifiers.control || stroke.modifiers.alt {
                    return;
                }
                let busy = this.submitting_score || this.submitting_reveal;
                if stroke.key.eq_ignore_ascii_case("z") && this.feedback.is_none() && !busy {
                    if let Some(d) = &mut this.draft
                        && d.undo_step()
                    {
                        cx.stop_propagation();
                        this.sync_board(cx);
                    }
                } else if stroke.key == "enter" {
                    if this.feedback.is_some() {
                        cx.stop_propagation();
                        this.advance(cx);
                    } else if !busy
                        && this
                            .draft
                            .as_ref()
                            .is_some_and(CheckerPracticeDraft::can_submit)
                    {
                        cx.stop_propagation();
                        this.check_move(cx);
                    }
                } else if stroke.key.eq_ignore_ascii_case("r") && this.feedback.is_none() && !busy {
                    cx.stop_propagation();
                    this.reveal_answer(cx);
                }
            }))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_panel()
                            .tabular_nums()
                            .text_color(p.text)
                            .child(format!(
                                "{} / {} · {} · {} {} · {} {}",
                                self.index + 1,
                                self.items.len(),
                                hit.match_name,
                                pb("gameNumber"),
                                hit.position.game_no,
                                pb("moveNumber"),
                                hit.position.ply
                            )),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_meta()
                            .text_color(p.muted)
                            .child(pb("practicePrompt")),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(410.0))
                    .rounded(px(8.0))
                    .overflow_hidden()
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .child(self.board.clone()),
            );

        if loading {
            root = root.child(
                div()
                    .text_meta()
                    .text_color(p.muted)
                    .child(pb("loadingPracticeAnswer")),
            );
        }

        if let Some(err) = self.error.clone() {
            root = root.child(StatusBanner::new("sim-prac-err", BannerKind::Error, err).palette(p));
        }

        if let Some(fb) = &self.feedback {
            let mut fb_box = div()
                .v_flex()
                .gap(px(8.0))
                .p(px(12.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface_alt);

            match fb {
                SimilarPracticeFeedback::Scored(score) => {
                    let session = ent.clone();
                    let loss_color = if score.equity_loss <= 0.0005 {
                        p.success_text
                    } else if score.equity_loss < 0.05 {
                        p.warning_text
                    } else {
                        p.danger_text
                    };
                    let metric = |lbl: &'static str, val: String, val_color: gpui_kit::Hsla| {
                        div()
                            .v_flex()
                            .gap(px(2.0))
                            .child(div().text_meta().text_color(p.muted).child(lbl))
                            .child(
                                div()
                                    .text_body()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .tabular_nums()
                                    .text_color(val_color)
                                    .child(val),
                            )
                    };
                    fb_box = fb_box
                        .child(move_preview_radios(
                            "sim-prac-arrow-target",
                            self.preview_choice,
                            [
                                (ArrowComparisonTarget::YourMove, pb("practiceYourMove")),
                                (ArrowComparisonTarget::BestPlay, pb("practiceBestPlay")),
                            ],
                            move |target, _, cx| {
                                session.update(cx, |v, cx| {
                                    v.preview_choice = target;
                                    v.sync_board(cx);
                                });
                            },
                        ))
                        .child(
                            div()
                                .h_flex()
                                .flex_wrap()
                                .items_start()
                                .gap(px(20.0))
                                .child(metric(
                                    rm("loss"),
                                    format_decimal(locale, score.equity_loss, 3, 6),
                                    loss_color,
                                ))
                                .child(metric(
                                    pb("practiceYourMove"),
                                    format!(
                                        "{} ({})",
                                        localize_decision(locale, &score.played),
                                        score
                                            .played_equity
                                            .map(|e| format_equity(locale, e))
                                            .unwrap_or_else(|| "—".into()),
                                    ),
                                    p.text,
                                ))
                                .child(metric(
                                    rm("best"),
                                    format!(
                                        "{} ({})",
                                        localize_decision(locale, &score.best),
                                        score
                                            .best_equity
                                            .map(|e| format_equity(locale, e))
                                            .unwrap_or_else(|| "—".into()),
                                    ),
                                    p.text,
                                )),
                        );
                }
                SimilarPracticeFeedback::Revealed(ans) => {
                    fb_box = fb_box.child(div().text_body().text_color(p.text).child(format!(
                        "{}: {} ({}{})",
                        rm("best"),
                        localize_decision(locale, &ans.best),
                        ans.engine,
                        ans.depth
                            .as_deref()
                            .map(|d| format!(" · {d}"))
                            .unwrap_or_default()
                    )));
                }
            }

            root = root.child(fb_box);
        }

        // Action strip
        let mut actions = crate::ui::modal::dialog_footer_row(p).justify_between();
        let mut left_actions = div().h_flex().flex_wrap().items_center().gap(px(8.0));
        if self.feedback.is_none() {
            let ent_u = ent.clone();
            let ent_c = ent.clone();
            let ent_r = ent.clone();
            left_actions = left_actions
                .child(
                    ActionButton::new("sim-prac-undo")
                        .icon(ActionIconName::Undo)
                        .label(I18n::t(locale, "play", "undo"))
                        .shortcut("Z")
                        .disabled(loading || !can_undo)
                        .palette(p)
                        .on_click(move |_, _, cx| {
                            ent_u.update(cx, |v, cx| {
                                if let Some(d) = &mut v.draft
                                    && d.undo_step()
                                {
                                    v.sync_board(cx);
                                }
                            });
                        }),
                )
                .child(
                    ActionButton::new("sim-prac-check")
                        .icon(ActionIconName::Confirm)
                        .label(if forced_pass {
                            I18n::t(locale, "play", "pass")
                        } else {
                            pb("practiceCheckMove")
                        })
                        .shortcut("Enter")
                        .primary()
                        .disabled(loading || !can_submit)
                        .palette(p)
                        .on_click(move |_, _, cx| ent_c.update(cx, |v, cx| v.check_move(cx))),
                )
                .child(
                    ActionButton::new("sim-prac-reveal")
                        .icon(ActionIconName::View)
                        .label(rm("reveal"))
                        .disabled(loading)
                        .palette(p)
                        .on_click(move |_, _, cx| ent_r.update(cx, |v, cx| v.reveal_answer(cx))),
                );
        }

        let ent_adv = ent.clone();
        let next_label = if self.submitting_score {
            pb("practiceSkipScoring")
        } else {
            rm(if is_last { "finish" } else { "next" })
        };
        let right_actions = div()
            .h_flex()
            .items_center()
            .gap(px(8.0))
            .child(
                ActionButton::new("sim-prac-close")
                    .icon(ActionIconName::Close)
                    .label(rm("close"))
                    .palette(p)
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .child(
                ActionButton::new("sim-prac-advance")
                    .icon(ActionIconName::Next)
                    .label(next_label)
                    .variant(if self.feedback.is_some() {
                        ActionButtonVariant::Primary
                    } else {
                        ActionButtonVariant::Default
                    })
                    .palette(p)
                    .on_click(move |_, _, cx| ent_adv.update(cx, |v, cx| v.advance(cx))),
            );

        actions = actions.child(left_actions).child(right_actions);
        root.child(actions).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{WindowOptions, test::TestWindowExt};

    /// The error of a background task that ended without a result.
    fn failed_task() -> tokio::task::JoinError {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async {
                let task = tokio::spawn(std::future::pending::<()>());
                task.abort();
                task.await.unwrap_err()
            })
    }

    fn summary() -> PendingPracticeSummaryPayload {
        PendingPracticeSummaryPayload {
            id: Uuid::new_v4(),
            completed_at: Utc::now(),
            total_positions: 3,
            losses: vec![0.0, 0.1, 0.0],
            is_retry: false,
        }
    }

    #[tokio::test]
    async fn pending_rounds_retry_only_when_the_originating_library_reopens() {
        use neondojo::runtime::{CoreConfig, CoreRuntime};
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("A.sqlite3");
        let b = dir.path().join("B.sqlite3");
        let open = |path| CoreRuntime::start(CoreConfig::on_library(path));
        let mut local = LocalUiState::default();
        let round = summary();
        // Keep unidentified rounds from older versions until their origin can be established.
        local
            .study
            .pending_similar_practice
            .push(PendingSimilarPractice {
                store: None,
                id: round.id,
                payload_json: serde_json::to_string(&round).unwrap(),
            });
        let origin = open(a.clone()).await.unwrap();
        let mut queue = PendingSimilarPracticeQueue::load_from_local_state(
            &local,
            practice_store(&origin.facade()),
        );
        assert!(queue.entries.is_empty());
        queue.enqueue(round.clone(), &mut local, None).unwrap();
        origin.shutdown().await.unwrap();

        for (path, should_save) in [(b, false), (a, true)] {
            let runtime = open(path).await.unwrap();
            let facade = runtime.facade();
            let mut queue =
                PendingSimilarPracticeQueue::load_from_local_state(&local, practice_store(&facade));
            let (saved, error) = save_pending(facade.clone(), queue.entries.clone()).await;
            assert!(error.is_none());
            assert_eq!(saved.contains(&round.id), should_save);
            for id in saved {
                queue.remove(id, &mut local, None).unwrap();
            }
            let history = facade.list_similar_practice_history(None).await.unwrap();
            assert_eq!(history.items.iter().any(|r| r.id == round.id), should_save);
            drop(facade);
            runtime.shutdown().await.unwrap();
        }
        assert_eq!(local.study.pending_similar_practice.len(), 1);
        assert!(local.study.pending_similar_practice[0].store.is_none());
    }

    #[gpui_kit::test]
    async fn cancelled_history_load_releases_retry(cx: &mut gpui_kit::TestAppContext) {
        use crate::tokio_bridge::TokioBridge;

        cx.update(|cx| cx.background_executor().allow_parking());
        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            TokioBridge::init(cx).unwrap();
            let facade = crate::app_context::closed_test_facade(cx);
            TokioBridge::use_shutdown_runtime_for_test(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| {
                    let mut view = SimilarPositionsView::new(None, window, cx);
                    view.facade = Some(facade);
                    view
                })
            })
            .unwrap()
        });
        let cursor = Uuid::new_v4();
        cx.update(|cx| {
            view.update(cx, |view, cx| {
                view.visible = true;
                view.history_next_cursor = Some(cursor);
                view.load_history(Some(cursor), cx);
                assert!(view.loading_history);
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(!view.loading_history, "history is still loading");
            assert!(view.history_error.is_some());
            assert_eq!(view.history_next_cursor, Some(cursor));
        });
        cx.update_window(window, |_, window, cx| {
            use gpui_kit::test::TestWindowExt;
            window.render_frame(cx);
            assert!(window.find("similar-history-error").visible());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn a_failed_flush_task_keeps_the_summaries_and_retry(cx: &mut gpui_kit::TestAppContext) {
        let (_window, parent) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            let mut parent = None;
            let window = gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let view = cx.new(|cx| SimilarPositionsView::new(None, window, cx));
                parent = Some(view.clone());
                view
            })
            .unwrap();
            (window, parent.unwrap())
        });
        cx.update(|cx| {
            parent.update(cx, |view, cx| {
                view.enqueue_pending_summary(summary(), cx);
                view.flushing_pending = true;
                view.finish_flush(Err(failed_task()), cx);
                assert!(!view.flushing_pending, "Retry stays disabled");
                assert!(view.pending_retry_error.is_some(), "the failure is hidden");
                assert_eq!(view.pending_queue.entries.len(), 1);
            });
        });
    }

    #[gpui_kit::test]
    fn a_failed_summary_save_task_releases_the_dialog(cx: &mut gpui_kit::TestAppContext) {
        let session = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            let mut session = None;
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let parent = cx.new(|cx| SimilarPositionsView::new(None, window, cx));
                let busy = ModalBusyLock::new_entity(false, cx);
                let view = cx.new(|cx| {
                    SimilarPracticeSessionView::new(None, Vec::new(), parent, busy, window, cx)
                });
                session = Some(view.clone());
                view
            })
            .unwrap();
            session.unwrap()
        });
        cx.update(|cx| {
            session.update(cx, |view, cx| {
                let payload = summary();
                view.saving_summary = true;
                view.busy.set_busy_cx(true, cx);
                view.finish_summary_save::<()>(payload.clone(), payload.id, Err(failed_task()), cx);
                assert!(!view.saving_summary);
                assert!(!view.busy.is_busy_cx(cx), "the dialog stays locked");
                assert!(view.summary_save_error.is_some(), "the failure is hidden");
                assert!(!view.summary_saved);
            });
        });
    }

    #[gpui_kit::test]
    fn similar_move_preview_radios_follow_scored_feedback(cx: &mut gpui_kit::TestAppContext) {
        let (window, session) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let parent = cx.new(|cx| SimilarPositionsView::new(None, window, cx));
                let busy = ModalBusyLock::new_entity(false, cx);
                let hit = SimilarHit {
                    position: super::super::tests::sample_position(
                        Uuid::new_v4(),
                        Uuid::new_v4(),
                        1,
                        1,
                    ),
                    match_name: "Practice".into(),
                    white: "White".into(),
                    black: "Black".into(),
                    distance: 0,
                    equity_loss: None,
                };
                cx.new(|cx| {
                    SimilarPracticeSessionView::new(None, vec![hit], parent, busy, window, cx)
                })
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            let group = "sim-prac-arrow-target";
            window.render_frame(cx);
            assert!(window.try_find(group).is_none());
            session.update(cx, |s, cx| {
                s.feedback = Some(SimilarPracticeFeedback::Scored(CheckerPracticeScore {
                    best: "8/5 6/5".into(),
                    played: "13/10 24/23".into(),
                    best_equity: None,
                    played_equity: None,
                    equity_loss: 0.04,
                    engine: None,
                    depth: None,
                }));
                s.sync_board(cx);
            });
            window.render_frame(cx);
            assert_eq!(
                window.within(group).find_by_label("Best play").checked(),
                Some(true)
            );
            for (index, label, target) in [
                (0usize, "Your move", ArrowComparisonTarget::YourMove),
                (1, "Best play", ArrowComparisonTarget::BestPlay),
            ] {
                window.within(group).click(index, cx);
                window.render_frame(cx);
                assert_eq!(
                    window.within(group).find_by_label(label).checked(),
                    Some(true)
                );
                assert_eq!(session.read(cx).preview_choice, target);
            }
        })
        .unwrap();
    }
}
