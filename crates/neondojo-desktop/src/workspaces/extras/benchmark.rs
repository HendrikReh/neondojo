//! Extras → Engine Benchmark (`BenchmarkWorkspace.tsx`, `BenchmarkComparison.tsx`,
//! `BenchmarkHistoryTable.tsx`, `BenchmarkSetupForm.tsx`).
//!
//! Features:
//! - Analysis vs Play-turn setup with per-engine remembered depth (`GNUbg` / `NeonGammon`)
//! - Live push updates via `facade.subscribe_benchmark_updates()`
//! - `BenchmarkComparison` computing median + min–max once >= 3 matching completed runs exist
//! - 1,000-run sortable `BenchmarkHistoryTable` with expandable hardware/SHA-256 details
//!   and inline delete confirmation
//! - Emits [`BenchmarkEvent::BusyChanged`] while queued or running

use crate::app_context::DesktopAppContext;
use crate::i18n::{current_locale, format_domain_error};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::table::{
    self,
    ColumnWidth::{Fill, Fixed},
};
use crate::ui::text_nav::{TextNavBar, TextNavDensity, TextNavItem, TextNavOrientation};
use crate::workspaces::extras::{engine_display_name, spawn_facade_read, spawn_facade_write};
use gpui_kit::{
    Context, EventEmitter, FontWeight, InteractiveElement, IntoElement, ListAlignment, ListState,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Task, TestSupportExt,
    Window,
    base::StyledExt,
    component::{
        Disableable,
        checkbox::Checkbox,
        radio::{Radio, RadioGroup},
    },
    div, list,
    prelude::FluentBuilder,
    px,
};
use neondojo::benchmarks::{
    BenchmarkReference, BenchmarkRequest, BenchmarkRun, PlayBenchmarkRequest,
};
use neondojo::settings::EngineInfo;
use neondojo_i18n::{
    I18n, Locale, Param, compare_locale_base, format_benchmark_duration, format_benchmark_ms,
    format_datetime_short_local, format_decimal, format_int, format_ply,
};
use neondojo_rules::options::engine_depths;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

/// The engines offered for benchmarking before the installed engines are known.
const BENCHMARK_ENGINES: [&str; 5] = ["gnubg", "bgsage", "neongammon", "tachiai", "puretd"];

/// Every depth some engine has for `purpose` (`analysis` or `play`), for
/// a depth bar that keeps its layout from engine to engine.
fn benchmark_depths(purpose: &str) -> Vec<i32> {
    let mut depths: Vec<i32> = BENCHMARK_ENGINES
        .into_iter()
        .flat_map(|engine| engine_depths(engine, purpose))
        .collect();
    depths.sort_unstable();
    depths.dedup();
    depths
}

/// Events emitted by [`BenchmarkWorkspace`] to [`super::ExtrasWorkspace`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BenchmarkEvent {
    BusyChanged(bool),
}

/// Measurement mode in the benchmark setup form.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum BenchmarkMode {
    #[default]
    Analysis,
    Play,
}

impl BenchmarkMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Analysis => "analysis",
            Self::Play => "play",
        }
    }
}

/// Sortable columns of the benchmark history table.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum BenchmarkHistorySort {
    #[default]
    Date,
    Engine,
    Plies,
    Total,
    Average,
    Status,
}

impl BenchmarkHistorySort {
    const ALL: [Self; 6] = [
        Self::Date,
        Self::Engine,
        Self::Plies,
        Self::Total,
        Self::Average,
        Self::Status,
    ];
}

/// Sort direction for the benchmark history table.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Asc,
    #[default]
    Desc,
}

/// Active sort column + direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BenchmarkHistoryOrder {
    pub sort: BenchmarkHistorySort,
    pub direction: SortDirection,
}

pub const DEFAULT_BENCHMARK_HISTORY_ORDER: BenchmarkHistoryOrder = BenchmarkHistoryOrder {
    sort: BenchmarkHistorySort::Date,
    direction: SortDirection::Desc,
};

/// Dates start newest first; other columns start ascending.
pub fn next_benchmark_history_order(
    current: BenchmarkHistoryOrder,
    sort: BenchmarkHistorySort,
) -> BenchmarkHistoryOrder {
    if current.sort == sort {
        BenchmarkHistoryOrder {
            sort,
            direction: match current.direction {
                SortDirection::Asc => SortDirection::Desc,
                SortDirection::Desc => SortDirection::Asc,
            },
        }
    } else {
        BenchmarkHistoryOrder {
            sort,
            direction: if sort == BenchmarkHistorySort::Date {
                SortDirection::Desc
            } else {
                SortDirection::Asc
            },
        }
    }
}

fn status_rank(status: &str) -> usize {
    match status {
        "running" => 0,
        "queued" => 1,
        "completed" => 2,
        "failed" => 3,
        "cancelled" => 4,
        _ => 5,
    }
}

fn measured_time(run: &BenchmarkRun, value: Option<f64>) -> Option<f64> {
    if run.status == "completed" {
        value.filter(|v| v.is_finite())
    } else {
        None
    }
}

/// Sorts one measurement type's history (`analysis` or `play`).
/// Runs without a measured time stay at the end in either direction, ties preserve
/// server newest-first order, and play mode maps `Total` sort back to `Date`.
pub fn sort_benchmark_runs(
    runs: &[BenchmarkRun],
    order: BenchmarkHistoryOrder,
    play: bool,
    locale: Locale,
) -> Vec<BenchmarkRun> {
    let effective = if play && order.sort == BenchmarkHistorySort::Total {
        DEFAULT_BENCHMARK_HISTORY_ORDER
    } else {
        order
    };
    let mut indexed: Vec<(usize, &BenchmarkRun)> = runs.iter().enumerate().collect();
    indexed.sort_by(|(idx_a, a), (idx_b, b)| {
        let ord = match effective.sort {
            BenchmarkHistorySort::Date => a.created_at.cmp(&b.created_at),
            BenchmarkHistorySort::Engine => {
                compare_locale_base(locale, &a.engine_name, &b.engine_name)
            }
            BenchmarkHistorySort::Plies => a.plies.cmp(&b.plies),
            BenchmarkHistorySort::Status => status_rank(&a.status).cmp(&status_rank(&b.status)),
            BenchmarkHistorySort::Total => {
                let va = measured_time(a, a.total_elapsed_ms);
                let vb = measured_time(b, b.total_elapsed_ms);
                return compare_optional_f64(va, vb, effective.direction, *idx_a, *idx_b);
            }
            BenchmarkHistorySort::Average => {
                let va = measured_time(
                    a,
                    if play {
                        a.average_turn_ms
                    } else {
                        a.average_move_ms
                    },
                );
                let vb = measured_time(
                    b,
                    if play {
                        b.average_turn_ms
                    } else {
                        b.average_move_ms
                    },
                );
                return compare_optional_f64(va, vb, effective.direction, *idx_a, *idx_b);
            }
        };
        let directed = match effective.direction {
            SortDirection::Asc => ord,
            SortDirection::Desc => ord.reverse(),
        };
        directed.then_with(|| idx_a.cmp(idx_b))
    });
    indexed.into_iter().map(|(_, run)| run.clone()).collect()
}

fn compare_optional_f64(
    va: Option<f64>,
    vb: Option<f64>,
    direction: SortDirection,
    idx_a: usize,
    idx_b: usize,
) -> Ordering {
    match (va, vb) {
        (None, None) => idx_a.cmp(&idx_b),
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => {
            let ord = a.total_cmp(&b);
            let directed = match direction {
                SortDirection::Asc => ord,
                SortDirection::Desc => ord.reverse(),
            };
            directed.then_with(|| idx_a.cmp(&idx_b))
        }
    }
}

/// Comparison aggregate over the 3 most recent identical completed benchmark runs.
#[derive(Debug, Clone)]
pub struct BenchmarkComparisonRow {
    pub run: BenchmarkRun,
    pub count: usize,
    pub median: f64,
    pub minimum: f64,
    pub maximum: f64,
}

/// Groups completed runs with identical machine, engine snapshot, ply, and protocol,
/// emitting median + min–max once at least 3 matching runs exist (using the 3 most
/// recently finished runs, matching `benchmark-comparison.ts`).
pub fn benchmark_comparisons(runs: &[BenchmarkRun]) -> Vec<BenchmarkComparisonRow> {
    let mut groups: BTreeMap<String, Vec<&BenchmarkRun>> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();

    for run in runs {
        let value = if run.play_reference.is_some() {
            run.average_turn_ms
        } else {
            run.average_move_ms
        };
        let Some(value) = value else { continue };
        if run.status != "completed" || !value.is_finite() || value <= 0.0 {
            continue;
        }
        let Ok(key) = serde_json::to_string(&(
            &run.machine,
            &run.engine_id,
            &run.engine_version,
            &run.engine_path,
            &run.engine_snapshot,
            run.plies,
            &run.reference,
            &run.protocol,
            &run.play_reference,
        )) else {
            continue;
        };
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(run);
    }

    let mut out = Vec::new();
    for key in order {
        let Some(mut group) = groups.remove(&key) else {
            continue;
        };
        if group.len() < 3 {
            continue;
        }
        group.sort_by_key(|a| std::cmp::Reverse(a.finished_at));
        let sample = &group[..3];
        let mut times: Vec<f64> = sample
            .iter()
            .filter_map(|run| {
                if run.play_reference.is_some() {
                    run.average_turn_ms
                } else {
                    run.average_move_ms
                }
            })
            .collect();
        if times.len() < 3 {
            continue;
        }
        times.sort_by(f64::total_cmp);
        out.push(BenchmarkComparisonRow {
            run: sample[0].clone(),
            count: 3,
            minimum: times[0],
            median: times[1],
            maximum: times[2],
        });
    }
    out
}

/// Extracts recorded thread count from a benchmark run snapshot (or legacy version string).
pub fn benchmark_thread_count(run: &BenchmarkRun) -> Option<i32> {
    let engine = run.engine_snapshot.as_ref().map(|s| &s.engine);
    if run.engine_id == "tachiai" {
        return engine
            .and_then(|e| e.tachiai.as_ref())
            .and_then(|s| i32::try_from(s.threads).ok());
    }
    if run.engine_id == "puretd" {
        return engine
            .and_then(|e| e.puretd.as_ref())
            .and_then(|s| i32::try_from(s.threads).ok());
    }
    if !matches!(run.engine_id.as_str(), "bgsage" | "neongammon") {
        return engine.and_then(|e| e.gnubg_threads);
    }
    if let Some(threads) = engine
        .and_then(|e| e.open_sage.as_ref())
        .and_then(|s| i32::try_from(s.threads).ok())
    {
        return Some(threads);
    }
    // Legacy format: "...; threads 4; ..."
    for part in run.engine_version.split(';') {
        if let Some(rest) = part.trim().strip_prefix("threads ")
            && let Ok(n) = rest.trim().parse::<i32>()
        {
            return Some(n);
        }
    }
    None
}

fn preferred_depth_for_engine(engine_id: &str) -> i32 {
    if matches!(engine_id, "bgsage" | "neongammon") {
        2
    } else {
        3
    }
}

fn resolve_preferred_depth(engine_id: &str, available: &[i32]) -> Option<i32> {
    let pref = preferred_depth_for_engine(engine_id);
    if available.contains(&pref) {
        Some(pref)
    } else {
        available.first().copied()
    }
}

fn benchmark_status_label(locale: Locale, status: &str) -> String {
    match status {
        "queued" | "running" | "completed" | "failed" | "cancelled" => {
            I18n::t(locale, "benchmark", status).to_string()
        }
        other => other.to_string(),
    }
}

fn benchmark_progress_label(locale: Locale, run: &BenchmarkRun) -> String {
    if let Some(play_ref) = &run.play_reference {
        I18n::format(
            locale,
            "benchmark",
            "playProgress",
            &[
                ("completed", Param::from(i64::from(run.completed_turns))),
                ("total", Param::from(i64::from(play_ref.total_turns))),
            ],
        )
    } else {
        I18n::format(
            locale,
            "benchmark",
            "progress",
            &[
                ("completed", Param::from(i64::from(run.completed_games))),
                (
                    "total",
                    Param::from(i64::from(
                        run.reference.as_ref().map_or(0, |r| r.total_games),
                    )),
                ),
                ("moves", Param::from(i64::from(run.analyzed_moves))),
                (
                    "totalMoves",
                    Param::from(i64::from(
                        run.reference.as_ref().map_or(0, |r| r.total_moves),
                    )),
                ),
            ],
        )
    }
}

/// Complete GPUI Engine Benchmark sub-workspace.
pub struct BenchmarkWorkspace {
    visible: bool,
    mode: BenchmarkMode,
    reference: Option<BenchmarkReference>,
    engines: Vec<EngineInfo>,
    engine_id: String,
    default_analysis_plies: i32,
    default_play_plies: Option<i32>,
    analysis_depths_by_engine: HashMap<String, Vec<i32>>,
    play_depths_by_engine: HashMap<String, i32>,
    runs: Vec<BenchmarkRun>,
    queue_active: bool,
    loading: bool,
    history_loading: bool,
    refresh_pending: bool,
    dirty_while_hidden: bool,
    starting: Option<BenchmarkMode>,
    cancelling: Option<Uuid>,
    deleting: Option<Uuid>,
    confirming_delete: Option<Uuid>,
    expanded_details: HashSet<Uuid>,
    expanded_comparison: HashSet<Uuid>,
    methodology_open: bool,
    history_order: BenchmarkHistoryOrder,
    history_list_state: ListState,
    error_message: Option<SharedString>,
    _load_task: Option<Task<()>>,
    _history_task: Option<Task<()>>,
    _start_task: Option<Task<()>>,
    _cancel_task: Option<Task<()>>,
    _delete_task: Option<Task<()>>,
    _push_task: Option<Task<()>>,
}

impl BenchmarkWorkspace {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let reference = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
            .map(|f| f.benchmark_reference());

        let order =
            table::Layout::new("benchmark-history", cx)
                .sort()
                .and_then(|(index, descending)| {
                    BenchmarkHistorySort::ALL
                        .get(index)
                        .map(|&sort| BenchmarkHistoryOrder {
                            sort,
                            direction: if descending {
                                SortDirection::Desc
                            } else {
                                SortDirection::Asc
                            },
                        })
                });
        let mut ws = Self {
            visible: false,
            mode: BenchmarkMode::Analysis,
            reference,
            engines: Vec::new(),
            engine_id: "gnubg".to_string(),
            default_analysis_plies: 3,
            default_play_plies: None,
            analysis_depths_by_engine: HashMap::new(),
            play_depths_by_engine: HashMap::new(),
            runs: Vec::new(),
            queue_active: false,
            loading: false,
            history_loading: false,
            refresh_pending: false,
            dirty_while_hidden: false,
            starting: None,
            cancelling: None,
            deleting: None,
            confirming_delete: None,
            expanded_details: HashSet::new(),
            expanded_comparison: HashSet::new(),
            methodology_open: false,
            history_order: order.unwrap_or(DEFAULT_BENCHMARK_HISTORY_ORDER),
            history_list_state: ListState::new(0, ListAlignment::Top, px(240.0)),
            error_message: None,
            _load_task: None,
            _history_task: None,
            _start_task: None,
            _cancel_task: None,
            _delete_task: None,
            _push_task: None,
        };
        ws.start_push_listener(cx);
        ws
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        if visible {
            self.dirty_while_hidden = false;
            if self._push_task.is_none() {
                self.start_push_listener(cx);
            }
            self.reload_all(cx);
        }
    }

    fn start_push_listener(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let mut rx = facade.subscribe_benchmark_updates();
        let task = cx.spawn(async move |this, cx| {
            while let Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) =
                rx.recv().await
            {
                let alive = this
                    .update(cx, |ws, cx| {
                        if !ws.visible {
                            ws.dirty_while_hidden = true;
                        } else if ws.history_loading || ws.loading {
                            ws.refresh_pending = true;
                        } else {
                            ws.reload_history_only(cx);
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        });
        self._push_task = Some(task);
    }

    fn reload_all(&mut self, cx: &mut Context<Self>) {
        if let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        {
            self.reference = Some(facade.benchmark_reference());
        }
        let locale = current_locale(cx);
        let Some(read_task) = spawn_facade_read(cx, move |facade| async move {
            let engines = facade.list_engines().await;
            let history = facade.list_benchmarks().await;
            let settings = facade.get_settings().await.ok();
            (engines, history, settings)
        }) else {
            return;
        };

        self.loading = true;
        self.error_message = None;
        cx.notify();

        self._load_task = Some(cx.spawn(async move |this, cx| {
            let Ok((engines_res, history_res, settings)) = read_task.await else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                ws.loading = false;
                if let Some(settings) = settings {
                    ws.default_analysis_plies = settings.analysis_plies;
                    ws.default_play_plies = Some(settings.play_plies);
                }
                match engines_res {
                    Ok(catalog) => {
                        let current_ok =
                            catalog.iter().any(|e| e.id == ws.engine_id && e.available);
                        if !current_ok && let Some(first) = catalog.iter().find(|e| e.available) {
                            ws.engine_id = first.id.clone();
                        }
                        ws.engines = catalog;
                    }
                    Err(err) => {
                        ws.error_message = Some(format_domain_error(locale, &err).into());
                    }
                }
                match history_res {
                    Ok(hist) => {
                        ws.runs = hist.runs;
                        ws.set_queue_active(hist.active, cx);
                    }
                    Err(err) => {
                        if ws.error_message.is_none() {
                            ws.error_message = Some(format_domain_error(locale, &err).into());
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    fn reload_history_only(&mut self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let Some(read_task) =
            spawn_facade_read(
                cx,
                move |facade| async move { facade.list_benchmarks().await },
            )
        else {
            return;
        };
        self.history_loading = true;
        self.refresh_pending = false;
        self._history_task = Some(cx.spawn(async move |this, cx| {
            let Ok(res) = read_task.await else {
                let _ = this.update(cx, |ws, _| ws.history_loading = false);
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                ws.history_loading = false;
                let refresh_again = std::mem::take(&mut ws.refresh_pending);
                match res {
                    Ok(hist) => {
                        let was_active = ws.queue_active;
                        ws.runs = hist.runs;
                        ws.set_queue_active(hist.active, cx);
                        if was_active && !hist.active {
                            ws.reload_all(cx);
                            return;
                        }
                    }
                    Err(err) => {
                        ws.error_message = Some(format_domain_error(locale, &err).into());
                    }
                }
                if refresh_again && ws.visible {
                    ws.reload_history_only(cx);
                }
                cx.notify();
            });
        }));
    }

    fn set_queue_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.queue_active != active {
            self.queue_active = active;
            cx.emit(BenchmarkEvent::BusyChanged(active));
        }
    }

    fn active_engine(&self) -> Option<&EngineInfo> {
        self.engines
            .iter()
            .find(|e| e.id == self.engine_id && e.available)
    }

    fn selected_analysis_plies(&self) -> (Vec<i32>, Option<i32>) {
        let requested = self
            .analysis_depths_by_engine
            .get(&self.engine_id)
            .cloned()
            .unwrap_or_else(|| vec![self.default_analysis_plies]);
        let available = self
            .active_engine()
            .map(|e| e.plies.as_slice())
            .unwrap_or(&[]);
        let mut compatible: Vec<i32> = requested
            .iter()
            .copied()
            .filter(|ply| available.contains(ply))
            .collect();
        compatible.sort_unstable();
        compatible.dedup();
        if !requested.is_empty()
            && compatible.is_empty()
            && let Some(fb) = resolve_preferred_depth(&self.engine_id, available)
        {
            return (vec![fb], Some(fb));
        }
        (compatible, None)
    }

    fn supported_play_depths(&self) -> Vec<i32> {
        self.active_engine()
            .map(EngineInfo::play_depths)
            .unwrap_or_default()
    }

    fn selected_play_depth(&self) -> (Option<i32>, Option<i32>) {
        let supported = self.supported_play_depths();
        let requested = self
            .play_depths_by_engine
            .get(&self.engine_id)
            .copied()
            .or(self.default_play_plies)
            .unwrap_or_else(|| preferred_depth_for_engine(&self.engine_id));
        if supported.contains(&requested) {
            (Some(requested), None)
        } else {
            let fb = resolve_preferred_depth(&self.engine_id, &supported);
            (fb, fb)
        }
    }

    fn set_analysis_ply(&mut self, ply: i32, checked: bool, cx: &mut Context<Self>) {
        let (mut current, _) = self.selected_analysis_plies();
        match (current.binary_search(&ply), checked) {
            (Err(index), true) => current.insert(index, ply),
            (Ok(index), false) => {
                current.remove(index);
            }
            _ => return,
        }
        self.analysis_depths_by_engine
            .insert(self.engine_id.clone(), current);
        cx.notify();
    }

    fn start_analysis(&mut self, cx: &mut Context<Self>) {
        let (plies, _) = self.selected_analysis_plies();
        if self.starting.is_some()
            || self.queue_active
            || self.active_engine().is_none()
            || plies.is_empty()
        {
            return;
        }
        let engine_id = self.engine_id.clone();
        let locale = current_locale(cx);
        let Some(write_task) = spawn_facade_write(cx, move |facade| async move {
            facade
                .start_benchmark(BenchmarkRequest { engine_id, plies })
                .await
        }) else {
            return;
        };
        self.starting = Some(BenchmarkMode::Analysis);
        self.error_message = None;
        cx.notify();

        self._start_task = Some(cx.spawn(async move |this, cx| {
            let res = write_task.await;
            let _ = this.update(cx, |ws, cx| {
                ws.starting = None;
                match res {
                    Ok(Ok(mut created)) => {
                        created.extend(ws.runs.clone());
                        ws.runs = created;
                        ws.set_queue_active(true, cx);
                        ws.reload_history_only(cx);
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

    fn start_play(&mut self, cx: &mut Context<Self>) {
        let (Some(plies), _) = self.selected_play_depth() else {
            return;
        };
        if self.starting.is_some() || self.queue_active || self.active_engine().is_none() {
            return;
        }
        let engine_id = self.engine_id.clone();
        let locale = current_locale(cx);
        let Some(write_task) = spawn_facade_write(cx, move |facade| async move {
            facade
                .start_play_benchmark(Some(PlayBenchmarkRequest { engine_id, plies }))
                .await
        }) else {
            return;
        };
        self.starting = Some(BenchmarkMode::Play);
        self.error_message = None;
        cx.notify();

        self._start_task = Some(cx.spawn(async move |this, cx| {
            let res = write_task.await;
            let _ = this.update(cx, |ws, cx| {
                ws.starting = None;
                match res {
                    Ok(Ok(created)) => {
                        ws.runs.insert(0, created);
                        ws.set_queue_active(true, cx);
                        ws.reload_history_only(cx);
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

    fn cancel_run(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.cancelling.is_some() {
            return;
        }
        let locale = current_locale(cx);
        let Some(write_task) = spawn_facade_write(cx, move |facade| async move {
            facade.cancel_benchmark(id).await
        }) else {
            return;
        };
        self.cancelling = Some(id);
        self.error_message = None;
        cx.notify();

        self._cancel_task = Some(cx.spawn(async move |this, cx| {
            let res = write_task.await;
            let _ = this.update(cx, |ws, cx| {
                ws.cancelling = None;
                match res {
                    Ok(Ok(_)) => ws.reload_history_only(cx),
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

    fn delete_run(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.deleting.is_some() {
            return;
        }
        let locale = current_locale(cx);
        let Some(write_task) = spawn_facade_write(cx, move |facade| async move {
            facade.delete_benchmark(id).await
        }) else {
            return;
        };
        self.deleting = Some(id);
        self.error_message = None;
        cx.notify();

        self._delete_task = Some(cx.spawn(async move |this, cx| {
            let res = write_task.await;
            let _ = this.update(cx, |ws, cx| {
                ws.deleting = None;
                match res {
                    Ok(Ok(())) => {
                        ws.runs.retain(|r| r.id != id);
                        ws.confirming_delete = None;
                        ws.expanded_details.remove(&id);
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

    fn render_setup_panel(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let play = self.mode == BenchmarkMode::Play;
        let can_start_base = self.starting.is_none() && !self.queue_active && !self.loading;
        let (selected_analysis, analysis_fallback) = self.selected_analysis_plies();
        let (selected_play, play_fallback) = self.selected_play_depth();
        let supported_play = self.supported_play_depths();
        let active_engine = self.active_engine();
        let entity = cx.entity().clone();

        let engines: Vec<_> = if self.engines.is_empty() {
            BENCHMARK_ENGINES
                .into_iter()
                .map(|id| (id.to_owned(), engine_display_name(id).to_owned(), true))
                .collect()
        } else {
            self.engines
                .iter()
                .map(|eng| (eng.id.clone(), eng.name.clone(), eng.available))
                .collect()
        };
        let engine_row = RadioGroup::horizontal("benchmark-engine-group")
            .flex_none()
            .selected_index(engines.iter().position(|(id, _, _)| id == &self.engine_id))
            .children(engines.iter().map(|(_, name, available)| {
                let label = if *available {
                    name.clone()
                } else {
                    format!(
                        "{name} ({})",
                        I18n::t(locale, "engine-match", "unavailable")
                    )
                };
                Radio::from(label).disabled(!available)
            }))
            .disabled(self.starting.is_some())
            .on_change(cx.listener(move |ws, &index: &usize, _, cx| {
                ws.engine_id.clone_from(&engines[index].0);
                cx.notify();
            }));

        let mode_nav = {
            let ent = entity.clone();
            TextNavBar::new(
                "benchmark-mode-nav",
                vec![
                    TextNavItem::new("analysis", I18n::t(locale, "benchmark", "matchAnalysis")),
                    TextNavItem::new("play", I18n::t(locale, "benchmark", "playLatency")),
                ],
            )
            .orientation(TextNavOrientation::Horizontal)
            .density(TextNavDensity::Compact)
            .active(Some(self.mode.as_str()))
            .palette(p)
            .on_select(move |id, _, cx| {
                let next = if id == "play" {
                    BenchmarkMode::Play
                } else {
                    BenchmarkMode::Analysis
                };
                ent.update(cx, |ws, cx| {
                    ws.mode = next;
                    cx.notify();
                });
            })
        };

        let controls =
            if play {
                let all_play = benchmark_depths("play");
                let ply_bar = RadioGroup::horizontal("benchmark-play-depth-group")
                    .flex_none()
                    .selected_index(all_play.iter().position(|&ply| selected_play == Some(ply)))
                    .children(all_play.iter().map(|&ply| {
                        Radio::from(format_ply(locale, ply as u32))
                            .disabled(!supported_play.contains(&ply))
                    }))
                    .disabled(self.starting.is_some())
                    .on_change(cx.listener(move |ws, &index: &usize, _, cx| {
                        ws.play_depths_by_engine
                            .insert(ws.engine_id.clone(), all_play[index]);
                        cx.notify();
                    }));
                let start_ent = entity.clone();
                let can_start_play =
                    can_start_base && selected_play.is_some() && active_engine.is_some();
                div()
                    .v_flex()
                    .gap(px(8.0))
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
                                    .child(div().text_label().text_color(p.muted).child(I18n::t(
                                        locale,
                                        "benchmark",
                                        "playPly",
                                    )))
                                    .child(ply_bar),
                            )
                            .child(
                                ActionButton::new("benchmark-start-play")
                                    .icon(ActionIconName::Play)
                                    .label(I18n::t(
                                        locale,
                                        "benchmark",
                                        if self.starting == Some(BenchmarkMode::Play) {
                                            "starting"
                                        } else {
                                            "startPlay"
                                        },
                                    ))
                                    .primary()
                                    .disabled(!can_start_play)
                                    .palette(p)
                                    .on_click(move |_, _, cx| {
                                        start_ent.update(cx, |ws, cx| ws.start_play(cx));
                                    }),
                            ),
                    )
                    .when_some(play_fallback, |this, fb| {
                        this.child(div().text_meta().text_color(p.warning_text).child(
                            I18n::format(
                                locale,
                                "benchmark",
                                "depthFallback",
                                &[("ply", Param::from(i64::from(fb)))],
                            ),
                        ))
                    })
                    .child(div().text_meta().text_color(p.muted).child(I18n::t(
                        locale,
                        "benchmark",
                        "playTiming",
                    )))
                    .when_some(self.default_play_plies, |this, ply| {
                        this.child(div().text_meta().text_color(p.muted).child(I18n::format(
                            locale,
                            "benchmark",
                            "playDepth",
                            &[("ply", Param::from(i64::from(ply)))],
                        )))
                    })
            } else {
                let all_analysis = benchmark_depths("analysis");
                let available = active_engine.map(|e| e.plies.as_slice()).unwrap_or(&[]);
                let mut ply_bar = div().h_flex().items_center().gap(px(6.0)).flex_wrap();
                for ply in all_analysis {
                    let supported = available.contains(&ply);
                    let checked = selected_analysis.contains(&ply);
                    ply_bar = ply_bar.child(
                        Checkbox::new(SharedString::from(format!("bench-analysis-ply-{ply}")))
                            .label(format_ply(locale, ply as u32))
                            .checked(checked)
                            .disabled(!supported || self.starting.is_some())
                            .on_change(cx.listener(move |ws, &checked, _, cx| {
                                ws.set_analysis_ply(ply, checked, cx);
                            })),
                    );
                }
                let start_ent = entity.clone();
                let can_start_analysis = can_start_base
                    && self.reference.is_some()
                    && active_engine.is_some()
                    && !selected_analysis.is_empty();
                div()
                    .v_flex()
                    .gap(px(8.0))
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
                                    .child(div().text_label().text_color(p.muted).child(I18n::t(
                                        locale,
                                        "benchmark",
                                        "plies",
                                    )))
                                    .child(ply_bar),
                            )
                            .child(
                                ActionButton::new("benchmark-start-analysis")
                                    .icon(ActionIconName::Play)
                                    .label(I18n::t(
                                        locale,
                                        "benchmark",
                                        if self.starting == Some(BenchmarkMode::Analysis) {
                                            "starting"
                                        } else {
                                            "start"
                                        },
                                    ))
                                    .primary()
                                    .disabled(!can_start_analysis)
                                    .palette(p)
                                    .on_click(move |_, _, cx| {
                                        start_ent.update(cx, |ws, cx| ws.start_analysis(cx));
                                    }),
                            ),
                    )
                    .when_some(analysis_fallback, |this, fb| {
                        this.child(div().text_meta().text_color(p.warning_text).child(
                            I18n::format(
                                locale,
                                "benchmark",
                                "depthFallback",
                                &[("ply", Param::from(i64::from(fb)))],
                            ),
                        ))
                    })
                    .child(div().text_meta().text_color(p.muted).child(I18n::t(
                        locale,
                        "benchmark",
                        "serial",
                    )))
            };

        div()
            .v_flex()
            .gap(px(12.0))
            .p(px(16.0))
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
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(div().text_label().text_color(p.muted).child(I18n::t(
                                locale,
                                "benchmark",
                                "engine",
                            )))
                            .child(engine_row),
                    )
                    .child(mode_nav),
            )
            .when(
                active_engine.is_none() && !self.engines.is_empty(),
                |this| {
                    this.child(div().text_meta().text_color(p.warning_text).child(I18n::t(
                        locale,
                        "benchmark",
                        "noEngine",
                    )))
                },
            )
            .child(controls)
            .when(self.queue_active, |this| {
                this.child(
                    StatusBanner::new(
                        "benchmark-queue-busy",
                        BannerKind::Info,
                        I18n::t(locale, "benchmark", "engineBusy"),
                    )
                    .palette(p),
                )
            })
    }

    fn render_active_runs(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let active: Vec<&BenchmarkRun> = self
            .runs
            .iter()
            .filter(|r| r.status == "running" || r.status == "queued")
            .collect();
        if active.is_empty() {
            return None;
        }
        let entity = cx.entity().clone();
        let mut section = div()
            .v_flex()
            .gap(px(8.0))
            .p(px(14.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.accent)
            .bg(p.surface)
            .child(div().text_panel().text_color(p.text).child(I18n::t(
                locale,
                "benchmark",
                "active",
            )));

        for run in active {
            let run_id = run.id;
            let progress_text = benchmark_progress_label(locale, run);
            let max_val = run
                .play_reference
                .as_ref()
                .map(|r| r.total_turns)
                .or_else(|| run.reference.as_ref().map(|r| r.total_games))
                .unwrap_or(1)
                .max(1);
            let cur_val = if run.play_reference.is_some() {
                run.completed_turns
            } else {
                run.completed_games
            }
            .clamp(0, max_val);
            let frac = cur_val as f32 / max_val as f32;
            let ent = entity.clone();

            section = section.child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .p(px(10.0))
                    .rounded(px(6.0))
                    .bg(p.surface_alt)
                    .child(
                        div()
                            .v_flex()
                            .gap(px(4.0))
                            .flex_1()
                            .child(
                                div()
                                    .text_label()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(format!(
                                        "{} · {} · {} · {}",
                                        I18n::t(
                                            locale,
                                            "benchmark",
                                            if run.play_reference.is_some() {
                                                "playLatency"
                                            } else {
                                                "matchAnalysis"
                                            }
                                        ),
                                        run.engine_name,
                                        format_ply(locale, run.plies as u32),
                                        benchmark_status_label(locale, &run.status),
                                    )),
                            )
                            .child(
                                div()
                                    .text_meta()
                                    .tabular_nums()
                                    .text_color(p.muted)
                                    .child(progress_text),
                            )
                            .when(run.status == "queued" || run.started_at.is_none(), |this| {
                                this.child(div().text_meta().text_color(p.muted).child(I18n::t(
                                    locale,
                                    "benchmark",
                                    "waiting",
                                )))
                            })
                            .child(
                                gpui_kit::component::progress::Progress::new(SharedString::from(
                                    format!("bench-progress-{run_id}"),
                                ))
                                .value(frac * 100.0)
                                .color(p.accent)
                                .w_full()
                                .h(px(6.0)),
                            ),
                    )
                    .child(
                        ActionButton::new(SharedString::from(format!("bench-cancel-{run_id}")))
                            .icon(ActionIconName::Cancel)
                            .label(I18n::t(
                                locale,
                                "benchmark",
                                if self.cancelling == Some(run_id) {
                                    "cancelling"
                                } else {
                                    "cancel"
                                },
                            ))
                            .disabled(self.cancelling.is_some())
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent.update(cx, |ws, cx| ws.cancel_run(run_id, cx));
                            }),
                    ),
            );
        }

        Some(section)
    }

    fn render_comparison_section(
        &self,
        mode_runs: &[BenchmarkRun],
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let groups = benchmark_comparisons(mode_runs);
        if groups.is_empty() {
            return None;
        }
        let heading = I18n::t(locale, "benchmark", "comparisonHeading");
        let col_median = I18n::t(locale, "benchmark", "median");
        let col_range = I18n::t(locale, "benchmark", "range");
        let entity = cx.entity().clone();

        let panel = div()
            .v_flex()
            .gap(px(4.))
            .p(px(14.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(div().text_panel().text_color(p.text).child(heading));
        let layout = table::Layout::new("benchmark-comparison", cx);
        let columns = layout.columns([
            (Fixed(200.), I18n::t(locale, "benchmark", "engineColumn")),
            (Fixed(70.), I18n::t(locale, "benchmark", "depth")),
            (Fixed(120.), col_median),
            (Fixed(180.), col_range),
            (Fill(90.), I18n::t(locale, "benchmark", "details")),
        ]);
        let cell = table::cells(&columns);
        let mut table =
            table::sized(
                "benchmark-comparison",
                p,
                columns.map(|(width, _)| width),
                6.,
            )
            .child(table::header("headings", p).children(
                columns.iter().enumerate().map(|(i, (width, label))| {
                    width.apply(if i < 4 {
                        layout.heading(i, label, p)
                    } else {
                        layout.head(i, p).child(*label)
                    })
                }),
            ));
        let groups = layout.sorted(groups, |row, col| match col {
            0 => table::SortKey::text(&row.run.engine_name),
            1 => table::SortKey::number(row.run.plies),
            2 => table::SortKey::number(row.median),
            3 => table::SortKey::number(row.minimum),
            _ => table::SortKey::Missing,
        });
        for (index, row) in groups.into_iter().enumerate() {
            let run = &row.run;
            let run_id = run.id;
            let expanded = self.expanded_comparison.contains(&run_id);
            let threads = benchmark_thread_count(run);
            let engine_cell = match threads {
                Some(n) => format!(
                    "{} · {}",
                    run.engine_name,
                    I18n::format(
                        locale,
                        "benchmark",
                        "threads",
                        &[("count", Param::from(i64::from(n)))]
                    )
                ),
                None => run.engine_name.clone(),
            };
            let range_str = format!(
                "{}–{}",
                format_decimal(locale, row.minimum, 2, 2),
                format_benchmark_ms(locale, row.maximum)
            );
            let ent = entity.clone();
            table = table.child(
                div()
                    .v_flex()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        table::row(("run", index), index + 2, p)
                            .text_color(p.text)
                            .child(cell(1).font_weight(FontWeight::MEDIUM).child(engine_cell))
                            .child(cell(2).child(format_ply(locale, run.plies as u32)))
                            .child(
                                cell(3)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format_benchmark_ms(locale, row.median)),
                            )
                            .child(cell(4).text_color(p.muted).child(range_str))
                            .child(
                                cell(5).child(
                                    crate::ui::disclosure_toggle(
                                        SharedString::from(format!("bench-cmp-details-{run_id}")),
                                        I18n::t(locale, "benchmark", "details"),
                                        expanded,
                                    )
                                    .on_click(
                                        move |&open, _, cx| {
                                            ent.update(cx, |ws, cx| {
                                                if open {
                                                    ws.expanded_comparison.insert(run_id);
                                                } else {
                                                    ws.expanded_comparison.remove(&run_id);
                                                }
                                                cx.notify();
                                            });
                                        },
                                    ),
                                ),
                            ),
                    )
                    .when(expanded, |this| {
                        let protocol = run
                            .play_reference
                            .as_ref()
                            .map(|r| r.protocol_id.as_str())
                            .or_else(|| run.protocol.as_ref().map(|pr| pr.id.as_str()))
                            .unwrap_or("—");
                        this.child(
                            div()
                                .v_flex()
                                .gap(px(2.0))
                                .px(px(12.0))
                                .py(px(8.0))
                                .bg(p.surface_alt)
                                .text_meta()
                                .text_color(p.muted)
                                .child(format!(
                                    "{} · {} · {}",
                                    run.machine.name, run.machine.os, run.machine.architecture
                                ))
                                .child(format!(
                                    "{}: {}",
                                    I18n::t(locale, "benchmark", "recordedEngineVersion"),
                                    run.engine_version
                                ))
                                .child(format!(
                                    "{}: {protocol}",
                                    I18n::t(locale, "benchmark", "protocol")
                                )),
                        )
                    }),
            );
        }

        Some(panel.child(table::scroll("benchmark-comparison-scroll", table)))
    }

    fn render_history_table(
        &self,
        mode_runs: &[BenchmarkRun],
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let play = self.mode == BenchmarkMode::Play;
        let sorted = sort_benchmark_runs(mode_runs, self.history_order, play, locale);
        let entity = cx.entity().clone();

        let layout = table::Layout::new("benchmark-history", cx);
        let details_width = layout.width(6, Fill(100.));
        use BenchmarkHistorySort::{Average, Date, Engine, Plies, Status, Total};
        let defaults = [
            (Date, "date", Fixed(145.)),
            (Engine, "engineColumn", Fixed(130.)),
            (Plies, "depth", Fixed(65.)),
            (Total, "total", Fixed(125.)),
            (
                Average,
                if play { "playAverage" } else { "average" },
                Fixed(140.),
            ),
            (Status, "status", Fixed(130.)),
        ];
        let columns = std::array::from_fn::<_, 6, _>(|index| {
            let (sort, label, width) = defaults[index];
            (sort, label, layout.width(index, width))
        });
        // Total time only exists in Analysis. Columns after it move left in Play.
        let index = move |i: usize| i + 1 - usize::from(play && i > 3);
        let cell = move |i: usize| columns[i].2.apply(table::cell(index(i)));
        let sort_header = |i: usize,
                           (sort, key, width): (
            BenchmarkHistorySort,
            &'static str,
            table::ColumnWidth,
        )| {
            let label = I18n::t(locale, "benchmark", key);
            let descending = (self.history_order.sort == sort)
                .then_some(self.history_order.direction == SortDirection::Desc);
            let ent = entity.clone();
            let head = gpui_kit::base::TableHead::new(
                SharedString::from(format!("bench-sort-{sort:?}")),
                index(i),
            )
            .child(table::sort_button(i, label, descending, p, move |_, cx| {
                ent.update(cx, |ws, cx| {
                    ws.history_order = next_benchmark_history_order(ws.history_order, sort);
                    table::update_preferences("benchmark-history", cx, |prefs| {
                        prefs.sort = Some(crate::local_state::TableSort::new(
                            i.to_string(),
                            ws.history_order.direction == SortDirection::Desc,
                        ));
                    });
                    cx.notify();
                });
            }));
            width.apply(layout.resize_head(head, i, p))
        };

        let container = div()
            .v_flex()
            .gap(px(8.0))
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
                    .child(div().text_panel().text_color(p.text).child(I18n::t(
                        locale,
                        "benchmark",
                        "history",
                    )))
                    .child(
                        div()
                            .text_meta()
                            .tabular_nums()
                            .text_color(p.muted)
                            .child(format_int(locale, sorted.len() as i64)),
                    ),
            );

        if self.loading && sorted.is_empty() {
            return container.child(div().text_body().text_color(p.muted).child(I18n::t(
                locale,
                "benchmark",
                "loading",
            )));
        }
        if sorted.is_empty() {
            return container.child(div().text_body().text_color(p.muted).child(I18n::t(
                locale,
                "benchmark",
                "empty",
            )));
        }

        let row_count = sorted.len();
        if self.history_list_state.item_count() != row_count {
            self.history_list_state.reset(row_count);
        }
        let sorted = Arc::new(sorted);
        let expanded_details = self.expanded_details.clone();
        let confirming_delete = self.confirming_delete;
        let deleting = self.deleting;

        // Table header row
        let header_row = table::header("headings", p)
            .children(
                columns
                    .into_iter()
                    .enumerate()
                    .filter(|(_, (sort, _, _))| !play || *sort != Total)
                    .map(|(i, column)| sort_header(i, column)),
            )
            .child(
                details_width
                    .apply(layout.resize_head(table::head(index(6)), 6, p))
                    .child(I18n::t(locale, "benchmark", "details")),
            );
        let list_height = px((row_count as f32 * 44.0).clamp(160.0, 520.0));
        let virtual_rows = list(self.history_list_state.clone(), move |row_index, _, _| {
            let Some(run) = sorted.get(row_index) else {
                return div().into_any_element();
            };
            let run_id = run.id;
            let expanded = expanded_details.contains(&run_id);
            let confirming = confirming_delete == Some(run_id);
            let is_active = run.status == "queued" || run.status == "running";

            let total_str = if run.status == "completed" {
                run.total_elapsed_ms
                    .map(|ms| format_benchmark_duration(locale, ms))
                    .unwrap_or_else(|| "—".to_string())
            } else {
                "—".to_string()
            };
            let avg_raw = if play {
                run.average_turn_ms
            } else {
                run.average_move_ms
            };
            let avg_str = if run.status == "completed" {
                avg_raw
                    .map(|ms| format_benchmark_ms(locale, ms))
                    .unwrap_or_else(|| "—".to_string())
            } else {
                "—".to_string()
            };

            let status_color = match run.status.as_str() {
                "completed" => p.success_text,
                "failed" => p.danger_text,
                "running" | "queued" => p.accent,
                _ => p.muted,
            };

            let ent_expand = entity.clone();
            let ent_del = entity.clone();
            let ent_confirm = entity.clone();
            let ent_keep = entity.clone();

            let mut row_line = table::row(("run", row_index), row_index + 2, p)
                .text_color(p.text)
                .child(
                    cell(0)
                        .text_color(p.muted)
                        .child(format_datetime_short_local(locale, run.created_at)),
                )
                .child(cell(1).child(run.engine_name.clone()))
                .child(cell(2).child(format_ply(locale, run.plies as u32)));

            if !play {
                row_line = row_line.child(cell(3).child(total_str));
            }

            row_line = row_line
                .child(cell(4).font_weight(FontWeight::MEDIUM).child(avg_str))
                .child(
                    cell(5)
                        .v_flex()
                        .child(
                            div()
                                .text_color(status_color)
                                .font_weight(FontWeight::MEDIUM)
                                .child(benchmark_status_label(locale, &run.status)),
                        )
                        .when(run.status != "completed", |this| {
                            this.child(
                                div()
                                    .text_micro()
                                    .text_color(p.muted)
                                    .child(benchmark_progress_label(locale, run)),
                            )
                        })
                        .when_some(run.error.clone(), |this, err_text| {
                            this.child(div().text_micro().text_color(p.danger_text).child(err_text))
                        }),
                )
                .child(
                    details_width
                        .apply(table::cell(index(6)))
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            crate::ui::disclosure_toggle(
                                SharedString::from(format!("bench-details-{run_id}")),
                                I18n::t(locale, "benchmark", "details"),
                                expanded,
                            )
                            .on_click(move |&open, _, cx| {
                                ent_expand.update(cx, |ws, cx| {
                                    if open {
                                        ws.expanded_details.insert(run_id);
                                    } else {
                                        ws.expanded_details.remove(&run_id);
                                    }
                                    ws.history_list_state.splice(row_index..row_index + 1, 1);
                                    cx.notify();
                                });
                            }),
                        )
                        .when(!is_active, |this| {
                            if confirming {
                                this.child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div().text_meta().text_color(p.danger_text).child(
                                                I18n::t(locale, "benchmark", "deleteQuestion"),
                                            ),
                                        )
                                        .child(
                                            ActionButton::new(SharedString::from(format!(
                                                "bench-confirm-del-{run_id}"
                                            )))
                                            .icon(ActionIconName::Delete)
                                            .label(I18n::t(
                                                locale,
                                                "benchmark",
                                                if deleting == Some(run_id) {
                                                    "deleting"
                                                } else {
                                                    "confirmDelete"
                                                },
                                            ))
                                            .danger_solid()
                                            .disabled(deleting.is_some())
                                            .palette(p)
                                            .on_click(move |_, _, cx| {
                                                ent_confirm
                                                    .update(cx, |ws, cx| ws.delete_run(run_id, cx));
                                            }),
                                        )
                                        .child(
                                            ActionButton::new(SharedString::from(format!(
                                                "bench-keep-{run_id}"
                                            )))
                                            .icon(ActionIconName::Cancel)
                                            .label(I18n::t(locale, "benchmark", "keepRun"))
                                            .disabled(deleting.is_some())
                                            .palette(p)
                                            .on_click(move |_, _, cx| {
                                                ent_keep.update(cx, |ws, cx| {
                                                    ws.confirming_delete = None;
                                                    ws.history_list_state
                                                        .splice(row_index..row_index + 1, 1);
                                                    cx.notify();
                                                });
                                            }),
                                        ),
                                )
                            } else {
                                this.child(
                                    ActionButton::new(SharedString::from(format!(
                                        "bench-del-{run_id}"
                                    )))
                                    .icon(ActionIconName::Delete)
                                    .tooltip(I18n::t(locale, "benchmark", "deleteRun"))
                                    .variant(ActionButtonVariant::Ghost)
                                    .dense_nav()
                                    .disabled(deleting.is_some())
                                    .palette(p)
                                    .on_click(
                                        move |_, _, cx| {
                                            ent_del.update(cx, |ws, cx| {
                                                ws.confirming_delete = Some(run_id);
                                                ws.history_list_state
                                                    .splice(row_index..row_index + 1, 1);
                                                cx.notify();
                                            });
                                        },
                                    ),
                                )
                            }
                        }),
                );

            div()
                .v_flex()
                .w_full()
                .border_b_1()
                .border_color(p.border)
                .child(row_line)
                .when(expanded, |this| {
                    let mut hardware_parts: Vec<String> = Vec::new();
                    if let Some(cpu) = &run.machine.cpu_model {
                        hardware_parts.push(cpu.clone());
                    }
                    if let Some(cpus) = run.machine.logical_cpus {
                        hardware_parts.push(I18n::format(
                            locale,
                            "benchmark",
                            "cpus",
                            &[("count", Param::from(i64::from(cpus)))],
                        ));
                    }
                    if let Some(mem) = run.machine.memory_bytes {
                        let gib = mem as f64 / (1024.0 * 1024.0 * 1024.0);
                        hardware_parts.push(format!("{} GiB", format_decimal(locale, gib, 0, 1)));
                    }
                    let reference = run
                        .play_reference
                        .as_ref()
                        .map(|r| (&r.id, &r.sha256))
                        .or_else(|| run.reference.as_ref().map(|r| (&r.id, &r.sha256)));
                    let protocol = run
                        .play_reference
                        .as_ref()
                        .map(|r| r.protocol_id.as_str())
                        .or_else(|| run.protocol.as_ref().map(|pr| pr.id.as_str()));

                    this.child(
                        div()
                            .v_flex()
                            .gap(px(3.0))
                            .px(px(12.0))
                            .py(px(8.0))
                            .bg(p.surface_alt)
                            .text_meta()
                            .text_color(p.muted)
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(format!(
                                        "{} · {} · {}",
                                        run.machine.name, run.machine.os, run.machine.architecture
                                    )),
                            )
                            .when(!hardware_parts.is_empty(), |d| {
                                d.child(hardware_parts.join(" · "))
                            })
                            .child(format!(
                                "{}: {}",
                                I18n::t(locale, "benchmark", "recordedEngineVersion"),
                                run.engine_version
                            ))
                            .when_some(run.startup_elapsed_ms, |d, ms| {
                                let init_label = I18n::t(locale, "benchmark", "initialization");
                                d.child(format!(
                                    "{init_label}: {}",
                                    format_benchmark_ms(locale, ms)
                                ))
                            })
                            .child(div().mono_font().child(run.engine_path.clone()))
                            .when_some(reference, |d, (id, _)| {
                                let id = SharedString::from(id.clone());
                                d.child(
                                    div()
                                        .id(SharedString::from(format!("bench-reference-{run_id}")))
                                        .test_support()
                                        .role(gpui_kit::Role::Label)
                                        .aria_label(I18n::t(locale, "benchmark", "reference"))
                                        .aria_value(id.clone())
                                        .mono_font()
                                        .child(id),
                                )
                            })
                            .when_some(protocol, |d, proto| {
                                d.child(div().mono_font().child(format!(
                                    "{}: {proto}",
                                    I18n::t(locale, "benchmark", "protocol")
                                )))
                            })
                            .when_some(reference, |d, (_, hash)| {
                                d.child(div().mono_font().child(format!("SHA-256: {hash}")))
                            }),
                    )
                })
                .into_any_element()
        })
        .w_full()
        .h(list_height);

        let rows_box = table::sized(
            "benchmark-history",
            p,
            columns
                .into_iter()
                .filter(|(sort, _, _)| !play || *sort != Total)
                .map(|(_, _, width)| width)
                .chain([details_width]),
            6.,
        )
        .child(header_row)
        .child(virtual_rows);

        container.child(table::scroll("benchmark-history-scroll", rows_box))
    }
}

impl EventEmitter<BenchmarkEvent> for BenchmarkWorkspace {}

impl Render for BenchmarkWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let play = self.mode == BenchmarkMode::Play;
        let mode_runs: Vec<BenchmarkRun> = self
            .runs
            .iter()
            .filter(|r| r.play_reference.is_some() == play)
            .cloned()
            .collect();
        let entity = cx.entity().clone();

        let ref_section = if !play {
            self.reference.as_ref().map(|reference| {
                let open = self.methodology_open;
                let ent = entity.clone();
                div()
                    .v_flex()
                    .gap(px(6.0))
                    .p(px(12.0))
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
                            .child(div().text_body().text_color(p.text).child(format!(
                                "{} · {}",
                                reference.name,
                                I18n::format(
                                    locale,
                                    "benchmark",
                                    "referenceFacts",
                                    &[
                                        ("points", Param::from(i64::from(reference.match_length))),
                                        ("games", Param::from(i64::from(reference.total_games))),
                                        ("moves", Param::from(i64::from(reference.total_moves))),
                                    ],
                                )
                            )))
                            .child(
                                crate::ui::disclosure_toggle(
                                    "bench-methodology-toggle",
                                    I18n::t(locale, "benchmark", "methodology"),
                                    open,
                                )
                                .on_click(move |&next, _, cx| {
                                    ent.update(cx, |ws, cx| {
                                        ws.methodology_open = next;
                                        cx.notify();
                                    });
                                }),
                            ),
                    )
                    .when(open, |this| {
                        this.child(
                            div()
                                .v_flex()
                                .gap(px(4.0))
                                .pt(px(6.0))
                                .border_t_1()
                                .border_color(p.border)
                                .text_meta()
                                .text_color(p.muted)
                                .child(format!(
                                    "{} · {}",
                                    I18n::format(
                                        locale,
                                        "benchmark",
                                        "referenceVersion",
                                        &[("version", Param::from(i64::from(reference.version)))],
                                    ),
                                    reference.id
                                ))
                                .child(
                                    div()
                                        .mono_font()
                                        .child(format!("SHA-256 {}", reference.sha256)),
                                )
                                .child(I18n::t(locale, "benchmark", "timing")),
                        )
                    })
            })
        } else {
            None
        };

        let retry_entity = entity.clone();

        div()
            .id("benchmark-workspace")
            .test_support()
            .v_flex()
            .gap(px(14.0))
            .child(div().text_body().text_color(p.muted).child(I18n::t(
                locale,
                "benchmark",
                "description",
            )))
            .when_some(self.error_message.clone(), |this, msg| {
                this.child(
                    StatusBanner::new("benchmark-error", BannerKind::Error, msg)
                        .palette(p)
                        .on_retry(I18n::t(locale, "benchmark", "retry"), move |_, _, cx| {
                            retry_entity.update(cx, |ws, cx| ws.reload_all(cx));
                        }),
                )
            })
            .child(self.render_setup_panel(p, locale, cx))
            .when_some(self.render_active_runs(p, locale, cx), |this, sec| {
                this.child(sec)
            })
            .when_some(ref_section, |this, sec| this.child(sec))
            .when_some(
                self.render_comparison_section(&mode_runs, p, locale, cx),
                |this, sec| this.child(sec),
            )
            .child(self.render_history_table(&mode_runs, p, locale, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use neondojo::benchmarks::Machine;

    fn sample_run(
        id_seed: u128,
        status: &str,
        plies: i32,
        avg_ms: Option<f64>,
        finished_sec: i64,
    ) -> BenchmarkRun {
        BenchmarkRun {
            engine_snapshot: None,
            id: Uuid::from_u128(id_seed),
            status: status.to_string(),
            created_at: Utc.timestamp_opt(1_700_000_000 + finished_sec, 0).unwrap(),
            started_at: Some(Utc.timestamp_opt(1_700_000_000 + finished_sec, 0).unwrap()),
            finished_at: Some(Utc.timestamp_opt(1_700_000_010 + finished_sec, 0).unwrap()),
            machine: Machine {
                id: Uuid::from_u128(1),
                name: "M4 Pro".into(),
                os: "macOS".into(),
                architecture: "aarch64".into(),
                cpu_model: Some("Apple M4 Pro".into()),
                logical_cpus: Some(14),
                memory_bytes: Some(64 * 1024 * 1024 * 1024),
            },
            engine_id: "gnubg".into(),
            engine_name: "GNUbg".into(),
            engine_version: "GNU Backgammon 1.08.003".into(),
            engine_path: "/usr/local/bin/gnubg".into(),
            plies,
            reference: None,
            protocol: None,
            play_reference: None,
            startup_elapsed_ms: None,
            total_elapsed_ms: avg_ms.map(|v| v * 460.0),
            average_move_ms: avg_ms,
            average_turn_ms: None,
            completed_games: 10,
            analyzed_moves: 460,
            completed_turns: 0,
            error: None,
        }
    }

    #[test]
    fn comparison_requires_at_least_three_matching_completed_runs_and_computes_median_and_range() {
        let two = vec![
            sample_run(1, "completed", 3, Some(10.0), 10),
            sample_run(2, "completed", 3, Some(12.0), 20),
        ];
        assert!(benchmark_comparisons(&two).is_empty());

        // 4 runs: oldest (100ms) is ignored because only the 3 most recently finished count.
        let four = vec![
            sample_run(1, "completed", 3, Some(100.0), 10),
            sample_run(2, "completed", 3, Some(18.0), 20),
            sample_run(3, "completed", 3, Some(12.0), 30),
            sample_run(4, "completed", 3, Some(15.0), 40),
            sample_run(5, "failed", 3, Some(1.0), 50),
        ];
        let cmp = benchmark_comparisons(&four);
        assert_eq!(cmp.len(), 1);
        assert_eq!(cmp[0].count, 3);
        assert!((cmp[0].minimum - 12.0).abs() < 1e-9);
        assert!((cmp[0].median - 15.0).abs() < 1e-9);
        assert!((cmp[0].maximum - 18.0).abs() < 1e-9);
        assert_eq!(cmp[0].run.id, Uuid::from_u128(4));
    }

    #[gpui_kit::test]
    fn benchmark_controls_remember_analysis_and_play_depths_per_engine(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{AppContext, WindowOptions, test::TestWindowExt};
        let (window, workspace) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(crate::local_state::LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| BenchmarkWorkspace::new(window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            let engines = "benchmark-engine-group";
            let play = "benchmark-play-depth-group";
            let two = "bench-analysis-ply-2";
            let three = "bench-analysis-ply-3";
            window.render_frame(cx);
            assert_eq!(
                window.within(engines).find_by_label("GNUbg").checked(),
                Some(true)
            );
            assert_eq!(window.find(three).disabled(), Some(true));
            workspace.update(cx, |ws, cx| {
                ws.engines = ["gnubg", "bgsage"]
                    .into_iter()
                    .map(|id| EngineInfo {
                        id: id.into(),
                        name: engine_display_name(id).into(),
                        available: true,
                        plies: if id == "gnubg" {
                            vec![1, 2, 3, 4, 5]
                        } else {
                            vec![2, 4]
                        },
                        version: None,
                        fork: None,
                        difficulty_presets: None,
                        max_parallel_threads: None,
                    })
                    .collect();
                cx.notify();
            });
            window.render_frame(cx);
            window.click(two, cx);
            window.render_frame(cx);
            assert_eq!(workspace.read(cx).selected_analysis_plies().0, [2, 3]);
            window.within(engines).click(1usize, cx);
            window.render_frame(cx);
            assert_eq!(window.find(three).disabled(), Some(true));
            assert_eq!(window.find(two).checked(), Some(true));
            window.click(two, cx);
            window.render_frame(cx);
            assert!(workspace.read(cx).selected_analysis_plies().0.is_empty());
            window.click("text-nav-play", cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(play).find_by_label("3-ply").disabled(),
                Some(true)
            );
            assert_eq!(
                window.within(play).find_by_label("2-ply").checked(),
                Some(true)
            );
            window.within(engines).click(0usize, cx);
            window.render_frame(cx);
            window.within(play).click(0usize, cx);
            window.render_frame(cx);
            assert_eq!(workspace.read(cx).selected_play_depth().0, Some(1));
            window.within(engines).click(1usize, cx);
            window.render_frame(cx);
            assert_eq!(workspace.read(cx).selected_play_depth().0, Some(2));
            window.within(engines).click(0usize, cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(play).find_by_label("1-ply").checked(),
                Some(true)
            );
            window.click("text-nav-analysis", cx);
            window.render_frame(cx);
            assert_eq!(window.find(two).checked(), Some(true));
            assert_eq!(window.find(three).checked(), Some(true));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn tachiai_is_benchmarked_at_its_own_depths(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{AppContext, WindowOptions, test::TestWindowExt};
        // The depth bars hold every engine's depths.
        assert_eq!(benchmark_depths("analysis"), [1, 2, 3, 4, 5]);
        assert_eq!(benchmark_depths("play"), [1, 2, 3, 4]);
        let (window, workspace) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(crate::local_state::LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| BenchmarkWorkspace::new(window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            let engines = "benchmark-engine-group";
            let play = "benchmark-play-depth-group";
            window.render_frame(cx);
            // Offered before the installed engines are known.
            assert!(
                window
                    .within(engines)
                    .try_find_by_label("TachiAI")
                    .is_some()
            );
            workspace.update(cx, |ws, cx| {
                ws.engines = BENCHMARK_ENGINES
                    .into_iter()
                    .map(|id| EngineInfo {
                        id: id.into(),
                        name: engine_display_name(id).into(),
                        available: true,
                        plies: engine_depths(id, "analysis"),
                        version: None,
                        fork: None,
                        difficulty_presets: None,
                        max_parallel_threads: None,
                    })
                    .collect();
                cx.notify();
            });
            window.render_frame(cx);
            window.within(engines).click(3usize, cx);
            window.render_frame(cx);
            assert_eq!(workspace.read(cx).engine_id, "tachiai");
            assert_ne!(window.find("bench-analysis-ply-4").disabled(), Some(true));
            assert_eq!(window.find("bench-analysis-ply-5").disabled(), Some(true));
            window.click("text-nav-play", cx);
            window.render_frame(cx);
            // TachiAI plays a ply deeper than GNUbg.
            assert_ne!(
                window.within(play).find_by_label("4-ply").disabled(),
                Some(true)
            );
            window.within(play).click(3usize, cx);
            window.render_frame(cx);
            assert_eq!(workspace.read(cx).selected_play_depth().0, Some(4));
            window.within(engines).click(0usize, cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(play).find_by_label("4-ply").disabled(),
                Some(true)
            );
        })
        .unwrap();
    }

    #[test]
    fn a_tachiai_run_shows_the_threads_of_its_snapshot() {
        let mut run = sample_run(1, "completed", 3, Some(10.0), 10);
        run.engine_id = "tachiai".into();
        assert_eq!(benchmark_thread_count(&run), None);
        let snapshot = serde_json::json!({
            "engine": {
                "engine_id": "tachiai",
                "gnubg_path": "gnubg",
                "engine_version": "TachiAI (BGBlitz 3.4.2, TachiAI6_nf)",
                "gnubg_threads": 8,
                "tachiai": {
                    "bgblitz_home": "/Applications/BGBlitz",
                    "weight_set": "TachiAI6_nf",
                    "weights_fingerprint": "ab",
                    "port_version": "0.1.0",
                    "threads": 4
                }
            }
        });
        let mut whole = serde_json::to_value(&run).unwrap();
        whole["engine_snapshot"] = snapshot;
        let run: BenchmarkRun = serde_json::from_value(whole).unwrap();
        assert_eq!(benchmark_thread_count(&run), Some(4));
    }

    #[gpui_kit::test]
    async fn play_history_details_show_the_recorded_reference(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{AppContext, WindowOptions, test::TestWindowExt};
        let mut run = sample_run(1, "completed", 1, None, 10);
        let details = SharedString::from(format!("bench-details-{}", run.id));
        let reference = SharedString::from(format!("bench-reference-{}", run.id));
        let saved_id = "recorded-checker-turns-v1";
        run.play_reference = Some(
            serde_json::from_value(serde_json::json!({
                "id": saved_id,
                "sha256": "ab".repeat(32),
                "total_turns": 11,
                "protocol_id": "gnubg-checker-turn-v2"
            }))
            .unwrap(),
        );
        let (window, _) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                crate::configure_app(crate::local_state::LocalUiState::default(), false, cx);
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| {
                        let mut ws = BenchmarkWorkspace::new(window, cx);
                        ws.mode = BenchmarkMode::Play;
                        ws.runs.push(run);
                        ws
                    })
                })
            })
            .unwrap();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(reference.clone()).is_none());
            window.click(details.clone(), cx);
            assert_eq!(window.find(reference.clone()).value(), Some(saved_id));
            window.click(details, cx);
            assert!(window.try_find(reference).is_none());
        })
        .unwrap();
    }

    #[test]
    fn sort_benchmark_runs_keeps_unmeasured_last_and_orders_status_lifecycle() {
        let runs = vec![
            sample_run(1, "completed", 3, Some(25.0), 10),
            sample_run(2, "running", 3, None, 20),
            sample_run(3, "completed", 3, Some(10.0), 30),
            sample_run(4, "failed", 3, None, 40),
        ];

        let asc = sort_benchmark_runs(
            &runs,
            BenchmarkHistoryOrder {
                sort: BenchmarkHistorySort::Average,
                direction: SortDirection::Asc,
            },
            false,
            Locale::En,
        );
        assert_eq!(asc[0].id, Uuid::from_u128(3));
        assert_eq!(asc[1].id, Uuid::from_u128(1));
        assert_eq!(asc[2].id, Uuid::from_u128(2));
        assert_eq!(asc[3].id, Uuid::from_u128(4));

        let desc = sort_benchmark_runs(
            &runs,
            BenchmarkHistoryOrder {
                sort: BenchmarkHistorySort::Average,
                direction: SortDirection::Desc,
            },
            false,
            Locale::En,
        );
        assert_eq!(desc[0].id, Uuid::from_u128(1));
        assert_eq!(desc[1].id, Uuid::from_u128(3));
        assert_eq!(desc[2].id, Uuid::from_u128(2));

        let by_status = sort_benchmark_runs(
            &runs,
            BenchmarkHistoryOrder {
                sort: BenchmarkHistorySort::Status,
                direction: SortDirection::Asc,
            },
            false,
            Locale::En,
        );
        assert_eq!(by_status[0].status, "running");
        assert_eq!(by_status[1].status, "completed");
        assert_eq!(by_status[3].status, "failed");
    }

    #[gpui_kit::test]
    async fn benchmark_history_virtualizes_1000_runs_and_defers_collapsed_details(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{AppContext, WindowOptions, test::TestWindowExt};

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(crate::local_state::LocalUiState::default(), false, cx);
        });

        let runs: Vec<BenchmarkRun> = (1..=1_000u128)
            .map(|i| sample_run(i, "completed", 3, Some(10.0 + (i as f64) * 0.01), i as i64))
            .collect();
        // Default sort is newest first (created_at desc): run 1000 is row 0, run 1 is row 999.
        let first_id = Uuid::from_u128(1_000);
        let last_id = Uuid::from_u128(1);

        let (window, _ws) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| {
                        let mut ws = BenchmarkWorkspace::new(window, cx);
                        ws.runs = runs;
                        ws
                    })
                })
            })
            .unwrap();

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("benchmark-history").visible());
            assert!(
                window
                    .try_find(SharedString::from(format!("bench-details-{first_id}")))
                    .is_some(),
                "first visible row must be rendered"
            );
            assert!(
                window
                    .try_find(SharedString::from(format!("bench-details-{last_id}")))
                    .is_none(),
                "offscreen row 999 must not be eagerly materialized in virtualized 1,000-run list"
            );
        })
        .unwrap();
    }
}
