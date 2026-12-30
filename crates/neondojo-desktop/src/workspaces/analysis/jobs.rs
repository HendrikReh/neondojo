//! Persistent `MatchAnalysisJobEntity` controller owned inside `AnalysisWorkspace`.
//!
//! Because `AnalysisWorkspace` keeps this entity alive independently of visible
//! tabs or active workspace selection, switching away to Library/Play/Study NEVER
//! cancels or drops running match/game/position analysis tracking, live
//! `watch_job_events` subscriptions, or the 1-second monotonic ETA estimator.

use super::state::{MonotonicRemainingTimer, TimerPhase};
use crate::app_context::DesktopAppContext;
use crate::i18n::{current_locale, format_domain_error, format_task_interruption};
use crate::tokio_bridge::TokioBridge;
use crate::ui::engine_choices::{EnginePurpose, depth_radios, engine_id, engine_radios};
use futures_util::StreamExt;
use gpui_kit::{App, Context, EventEmitter, Task, Window};
use neondojo::{
    api::{JobRequest, MatchAnalysisEngine, MatchAnalysisRequest, PositionJobKind},
    benchmarks::estimate::{AnalysisTimeEstimate, EstimateQuery, EstimateUnavailableReason},
    domain_error::{DomainError, ErrorKind},
    facade::{BackendFacade, FacadeFuture, JobEventStream},
    model::{Job, JobEvent},
    settings::EngineInfo,
};
use neondojo_i18n::{I18n, Locale, format_ply};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

const WATCH_RECONNECT_BASE_MS: u64 = 250;
const WATCH_RECONNECT_MAX_MS: u64 = 5_000;
const MAX_TRANSIENT_RECONCILE_RETRIES: u32 = 5;

pub(super) trait JobWatchBackend: Send + Sync + 'static {
    fn get_job(&self, id: Uuid) -> FacadeFuture<'_, Job>;
    fn watch_job_events(&self, id: Uuid, after: i64) -> FacadeFuture<'_, JobEventStream>;
}

impl JobWatchBackend for BackendFacade {
    fn get_job(&self, id: Uuid) -> FacadeFuture<'_, Job> {
        BackendFacade::get_job(self, id)
    }

    fn watch_job_events(&self, id: Uuid, after: i64) -> FacadeFuture<'_, JobEventStream> {
        BackendFacade::watch_job_events(self, id, after)
    }
}

pub(super) fn watch_reconnect_backoff(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(5);
    let ms = WATCH_RECONNECT_BASE_MS
        .saturating_mul(1u64 << shift)
        .min(WATCH_RECONNECT_MAX_MS);
    Duration::from_millis(ms)
}

/// Events emitted by [`MatchAnalysisJobEntity`] to [`super::AnalysisWorkspace`].
#[derive(Debug, Clone)]
pub enum AnalysisJobEvent {
    CalculationEngineChanged,
    GnubgAvailability(bool),
    /// A match or game job transitioned (progress, completed, failed, cancelled).
    MatchJobUpdated {
        match_id: Uuid,
        job: Job,
    },
    /// A single-position checker analysis job transitioned.
    PositionAnalysisJobUpdated {
        position_id: Uuid,
        job: Job,
    },
    /// A dice-equity job transitioned.
    DiceJobUpdated {
        position_id: Uuid,
        engine: MatchAnalysisEngine,
        job: Job,
    },
    DiceSubmissionFailed {
        position_id: Uuid,
        engine: MatchAnalysisEngine,
        message: String,
    },
    /// A job submission or cancellation failed.
    Error(String),
}

/// What the next match analysis uses. **Match** ▸ **Analyze again…** changes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisLaunchOptions {
    pub engine: MatchAnalysisEngine,
    pub plies: i32,
    pub scope_current_game: bool,
}

impl Default for AnalysisLaunchOptions {
    fn default() -> Self {
        Self {
            engine: MatchAnalysisEngine::Gnubg,
            plies: 3,
            scope_current_game: false,
        }
    }
}

fn supported_depth_or_highest(requested: i32, depths: &[i32]) -> Option<i32> {
    if depths.contains(&requested) {
        Some(requested)
    } else {
        depths.iter().copied().max()
    }
}

impl AnalysisLaunchOptions {
    fn clamp_depth(&mut self, engines: &[EngineInfo]) {
        if let Some(depth) = supported_depth_or_highest(
            self.plies,
            &EnginePurpose::Analysis.supported_depths(engines, self.engine),
        ) {
            self.plies = depth;
        }
    }
}

/// Persistent job tracker surviving workspace and tab switches.
pub struct MatchAnalysisJobEntity {
    pub engines: Vec<EngineInfo>,
    pub options: AnalysisLaunchOptions,
    pub estimate: Option<AnalysisTimeEstimate>,
    pub estimate_loading: bool,
    estimate_scope: Option<(Uuid, Option<i32>)>,
    estimate_task: Option<Task<()>>,
    pub active_match_jobs: HashMap<Uuid, Job>,
    pub active_position_jobs: HashMap<Uuid, Job>,
    pub active_dice_jobs: HashMap<Uuid, (MatchAnalysisEngine, Job)>,
    pub remaining: HashMap<Uuid, MonotonicRemainingTimer>,
    pub busy_submitting: bool,
    pub cancelling_jobs: HashMap<Uuid, bool>,
    pub last_error: Option<String>,
    watch_tasks: HashMap<Uuid, Task<()>>,
    reconcile_tasks: HashMap<Uuid, Task<()>>,
    watch_last_event_ids: HashMap<Uuid, i64>,
    watch_reconnect_attempts: HashMap<Uuid, u32>,
    countdown_task: Option<Task<()>>,
    timing_reads: HashMap<Uuid, Task<()>>,
    #[cfg(test)]
    pub(super) test_watch_backend: Option<Arc<dyn JobWatchBackend>>,
}

impl EventEmitter<AnalysisJobEvent> for MatchAnalysisJobEntity {}

impl MatchAnalysisJobEntity {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut entity = Self {
            engines: Vec::new(),
            options: AnalysisLaunchOptions::default(),
            estimate: None,
            estimate_loading: false,
            estimate_scope: None,
            estimate_task: None,
            active_match_jobs: HashMap::new(),
            active_position_jobs: HashMap::new(),
            active_dice_jobs: HashMap::new(),
            remaining: HashMap::new(),
            busy_submitting: false,
            cancelling_jobs: HashMap::new(),
            last_error: None,
            watch_tasks: HashMap::new(),
            reconcile_tasks: HashMap::new(),
            watch_last_event_ids: HashMap::new(),
            watch_reconnect_attempts: HashMap::new(),
            countdown_task: None,
            timing_reads: HashMap::new(),
            #[cfg(test)]
            test_watch_backend: None,
        };
        entity.refresh_engines(true, cx);
        entity
    }

    #[cfg(test)]
    pub(super) fn has_watch_task(&self, job_id: Uuid) -> bool {
        self.watch_tasks.contains_key(&job_id)
    }

    #[cfg(test)]
    pub(super) fn has_reconcile_task(&self, job_id: Uuid) -> bool {
        self.reconcile_tasks.contains_key(&job_id)
    }

    #[cfg(test)]
    pub(super) fn has_countdown_task(&self) -> bool {
        self.countdown_task.is_some()
    }

    #[cfg(test)]
    pub(super) fn ensure_countdown_ticker_for_test(&mut self, cx: &mut Context<Self>) {
        self.ensure_countdown_ticker(cx);
    }

    fn ensure_countdown_ticker(&mut self, cx: &mut Context<Self>) {
        if self.countdown_task.is_some() || self.remaining.is_empty() {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep_going = this
                    .update(cx, |state, cx| {
                        if state.remaining.is_empty() {
                            state.countdown_task = None;
                            return false;
                        }
                        let mut changed = false;
                        let mut refresh = Vec::new();
                        for (&id, timer) in &mut state.remaining {
                            if matches!(timer.state, Some(TimerPhase::Estimated)) {
                                timer.tick_one_second();
                                changed = true;
                            }
                            // The checkpoint may arrive between games, before the next
                            // engine lease starts. No further event is required at start.
                            if timer.needs_sample() && !state.timing_reads.contains_key(&id) {
                                refresh.push(id);
                            }
                        }
                        for id in refresh {
                            state.poll_remaining_time(id, cx);
                        }
                        if changed {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        });
        self.countdown_task = Some(task);
    }

    /// Loads available engines and default analysis settings from the backend.
    pub fn refresh_engines(&mut self, load_defaults: bool, cx: &mut Context<Self>) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let facade_clone = facade;
        let initial_selection = (self.options.engine, self.options.plies);
        let read = TokioBridge::read(cx, move || async move {
            let engines = facade_clone.list_engines().await?;
            let settings = if load_defaults {
                facade_clone.get_settings().await.ok()
            } else {
                None
            };
            Ok::<_, neondojo::domain_error::DomainError>((engines, settings))
        });

        cx.spawn(async move |this, cx| {
            let Ok(Ok((engines, settings))) = read.await else {
                return;
            };
            let _ = this.update(cx, |state, cx| {
                let previous_engine = state.options.engine;
                state.engines = engines;
                if (state.options.engine, state.options.plies) == initial_selection
                    && let Some(s) = settings
                {
                    state.options.engine = match s.analysis_engine.as_str() {
                        "neongammon" => MatchAnalysisEngine::NeonGammonNative,
                        "tachiai" => MatchAnalysisEngine::Tachiai,
                        "tachiai_enhanced" => MatchAnalysisEngine::TachiaiEnhanced,
                        "puretd" => MatchAnalysisEngine::Puretd,
                        _ => MatchAnalysisEngine::Gnubg,
                    };
                    state.options.plies = s.analysis_plies;
                }
                state.options.clamp_depth(&state.engines);
                if previous_engine != state.options.engine {
                    cx.emit(AnalysisJobEvent::CalculationEngineChanged);
                }
                if let Some((match_id, game_no)) = state.estimate_scope {
                    state.refresh_estimate(match_id, game_no, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Returns verified plies for `engine` (respecting unified ply convention:
    /// GNUbg 1..=5, NeonGammon 1..=4).
    pub fn allowed_plies(&self, engine: MatchAnalysisEngine) -> Vec<i32> {
        EnginePurpose::Analysis.supported_depths(&self.engines, engine)
    }

    pub fn engine_available(&self, engine: MatchAnalysisEngine) -> bool {
        EnginePurpose::Analysis.engine_available(&self.engines, engine)
    }

    fn supports_match_analysis(&self, engine: MatchAnalysisEngine, plies: i32) -> bool {
        self.engine_available(engine) && self.allowed_plies(engine).contains(&plies)
    }

    pub fn can_start_match(&self, engine: MatchAnalysisEngine, plies: i32) -> bool {
        !self.busy_submitting
            && self.supports_match_analysis(engine, plies)
            && !self.estimate.as_ref().is_some_and(|est| {
                est.engine_id == engine_id(engine)
                    && matches!(
                        est.unavailable_reason,
                        Some(EstimateUnavailableReason::EngineUnavailable)
                    )
            })
    }

    /// Whether an analysis with the chosen options can start now.
    pub fn can_start(&self) -> bool {
        self.can_start_match(self.options.engine, self.options.plies)
    }

    /// Engine and depth of the next analysis, once the engine is known to support them.
    pub fn next_analysis_name(&self, locale: Locale) -> Option<String> {
        let AnalysisLaunchOptions { engine, plies, .. } = self.options;
        self.allowed_plies(engine).contains(&plies).then(|| {
            let engine = crate::review::engine_display_name(engine_id(engine));
            format!("{engine} · {}", format_ply(locale, plies as u32))
        })
    }

    pub fn set_options(
        &mut self,
        engine: MatchAnalysisEngine,
        plies: i32,
        scope_current_game: bool,
        match_id: Option<Uuid>,
        current_game_no: Option<i32>,
        cx: &mut Context<Self>,
    ) {
        let previous_engine = self.options.engine;
        self.options = AnalysisLaunchOptions {
            engine,
            plies,
            scope_current_game,
        };
        self.options.clamp_depth(&self.engines);
        if previous_engine != engine {
            cx.emit(AnalysisJobEvent::CalculationEngineChanged);
        }
        cx.notify();
        if let Some(mid) = match_id {
            self.refresh_estimate(
                mid,
                if scope_current_game {
                    current_game_no
                } else {
                    None
                },
                cx,
            );
        }
    }

    /// Loads `AnalysisTimeEstimate` for the selected engine, ply depth, and scope.
    pub fn refresh_estimate(
        &mut self,
        match_id: Uuid,
        game_no: Option<i32>,
        cx: &mut Context<Self>,
    ) {
        self.estimate_scope = Some((match_id, game_no));
        self.estimate_task = None;
        self.estimate = None;
        self.estimate_loading = false;
        cx.notify();
        if !self.supports_match_analysis(self.options.engine, self.options.plies) {
            return;
        }
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        self.estimate_loading = true;

        let engine_id = engine_id(self.options.engine).to_string();
        let plies = self.options.plies;

        let read = TokioBridge::read(cx, move || async move {
            facade
                .estimate_analysis_time(
                    match_id,
                    EstimateQuery {
                        plies: Some(plies),
                        game_no,
                        engine_id: Some(engine_id),
                    },
                )
                .await
        });

        self.estimate_task = Some(cx.spawn(async move |this, cx| {
            let res = read.await;
            let _ = this.update(cx, |state, cx| {
                state.estimate_loading = false;
                if let Ok(Ok(est)) = res {
                    if est.engine_id == "gnubg" {
                        if matches!(
                            est.unavailable_reason,
                            Some(EstimateUnavailableReason::EngineUnavailable)
                        ) {
                            cx.emit(AnalysisJobEvent::GnubgAvailability(false));
                        } else if est.engine_version.is_some() {
                            cx.emit(AnalysisJobEvent::GnubgAvailability(true));
                        }
                    }
                    state.estimate = Some(est);
                }
                cx.notify();
            });
        }));
    }

    /// Checks for any already-running match or game job for `match_id` and attaches watchers.
    pub fn attach_existing_match_jobs(&mut self, match_id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let read = TokioBridge::read(cx, move || async move {
            facade.list_match_analysis_jobs(match_id, None).await
        });

        cx.spawn(async move |this, cx| {
            let Ok(Ok(runs)) = read.await else {
                return;
            };
            let _ = this.update(cx, |state, cx| {
                for run in runs {
                    if matches!(run.job.status.as_str(), "queued" | "running")
                        && !state.active_match_jobs.contains_key(&run.job.id)
                    {
                        let job = run.job;
                        state.track_match_job(match_id, job, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Starts a match or single-game analysis job via `facade.create_match_analysis`.
    pub fn start_match_analysis(
        &mut self,
        match_id: Uuid,
        game_no: Option<i32>,
        engine_override: Option<MatchAnalysisEngine>,
        plies_override: Option<i32>,
        cx: &mut Context<Self>,
    ) {
        let engine = engine_override.unwrap_or(self.options.engine);
        let plies = plies_override.unwrap_or(self.options.plies);
        if !self.can_start_match(engine, plies) {
            return;
        }
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            self.last_error = Some(I18n::t(current_locale(cx), "app", "error.network").to_string());
            cx.notify();
            return;
        };
        self.busy_submitting = true;
        self.last_error = None;
        cx.notify();

        let request = MatchAnalysisRequest {
            game_no,
            engine_id: Some(engine),
            plies: Some(plies),
        };

        let write = TokioBridge::write(cx, move || async move {
            facade.create_match_analysis(match_id, request).await
        });

        cx.spawn(async move |this, cx| {
            let res = write.await;
            let _ = this.update(cx, |state, cx| {
                state.busy_submitting = false;
                match res {
                    Ok(Ok(job)) => {
                        state.track_match_job(match_id, job.clone(), cx);
                        cx.emit(AnalysisJobEvent::MatchJobUpdated { match_id, job });
                    }
                    Ok(Err(err)) => {
                        let msg = format_job_error(current_locale(cx), &err);
                        state.last_error = Some(msg.clone());
                        cx.emit(AnalysisJobEvent::Error(msg));
                    }
                    Err(err) => {
                        let msg = format_task_interruption(current_locale(cx), &err);
                        state.last_error = Some(msg.clone());
                        cx.emit(AnalysisJobEvent::Error(msg));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Submits a single-position checker or dice calculation job (`create_position_job`).
    pub fn start_position_job(
        &mut self,
        position_id: Uuid,
        kind: PositionJobKind,
        engine: MatchAnalysisEngine,
        plies: Option<i32>,
        cx: &mut Context<Self>,
    ) {
        let submission_error = move |message| match kind {
            PositionJobKind::Dice => AnalysisJobEvent::DiceSubmissionFailed {
                position_id,
                engine,
                message,
            },
            PositionJobKind::Analysis => AnalysisJobEvent::Error(message),
        };
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            let msg = I18n::t(current_locale(cx), "app", "error.network").to_string();
            self.last_error = Some(msg.clone());
            cx.emit(submission_error(msg));
            cx.notify();
            return;
        };

        let request = JobRequest {
            position_id,
            kind,
            engine_id: Some(engine),
            plies: plies.or(Some(self.options.plies)),
        };

        let write = TokioBridge::write(cx, move || async move {
            facade.create_position_job(request).await
        });

        cx.spawn(async move |this, cx| {
            let res = write.await;
            let _ = this.update(cx, |state, cx| {
                match res {
                    Ok(Ok(job)) => match kind {
                        PositionJobKind::Analysis => {
                            state.track_position_job(position_id, job.clone(), cx);
                            cx.emit(AnalysisJobEvent::PositionAnalysisJobUpdated {
                                position_id,
                                job,
                            });
                        }
                        PositionJobKind::Dice => {
                            state.track_dice_job(position_id, engine, job.clone(), cx);
                            cx.emit(AnalysisJobEvent::DiceJobUpdated {
                                position_id,
                                engine,
                                job,
                            });
                        }
                    },
                    Ok(Err(err)) => {
                        let msg = format_job_error(current_locale(cx), &err);
                        state.last_error = Some(msg.clone());
                        cx.emit(submission_error(msg));
                    }
                    Err(err) => {
                        let msg = format_task_interruption(current_locale(cx), &err);
                        state.last_error = Some(msg.clone());
                        cx.emit(submission_error(msg));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Cancels a running/queued job via `facade.cancel_job`.
    pub fn cancel_job(&mut self, job_id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        self.cancelling_jobs.insert(job_id, true);
        cx.notify();

        let write = TokioBridge::write(cx, move || async move { facade.cancel_job(job_id).await });

        cx.spawn(async move |this, cx| {
            let res = write.await;
            let _ = this.update(cx, |state, cx| {
                state.cancelling_jobs.remove(&job_id);
                match res {
                    Ok(Ok(job)) => {
                        state.apply_job_snapshot(job, cx);
                    }
                    Ok(Err(err)) => {
                        let msg = format_job_error(current_locale(cx), &err);
                        state.last_error = Some(msg.clone());
                        cx.emit(AnalysisJobEvent::Error(msg));
                    }
                    Err(err) => {
                        let msg = format_task_interruption(current_locale(cx), &err);
                        state.last_error = Some(msg.clone());
                        cx.emit(AnalysisJobEvent::Error(msg));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn active_job_count(&self) -> usize {
        let is_active = |j: &Job| matches!(j.status.as_str(), "queued" | "running");
        self.active_match_jobs
            .values()
            .filter(|j| is_active(j))
            .count()
            + self
                .active_position_jobs
                .values()
                .filter(|j| is_active(j))
                .count()
            + self
                .active_dice_jobs
                .values()
                .filter(|(_, j)| is_active(j))
                .count()
    }

    pub fn active_jobs_for_match(&self, match_id: Uuid) -> Vec<&Job> {
        let mut jobs: Vec<&Job> = self
            .active_match_jobs
            .values()
            .filter(|j| {
                j.match_uuid == Some(match_id) && matches!(j.status.as_str(), "queued" | "running")
            })
            .collect();
        jobs.sort_by_key(|j| j.created_at);
        jobs
    }

    pub fn remaining_label(&self, locale: Locale, job_id: Uuid) -> Option<String> {
        let timer = self.remaining.get(&job_id)?;
        match timer.state {
            Some(TimerPhase::Queued) => {
                Some(I18n::t(locale, "analysis-remaining-time", "queued").to_string())
            }
            Some(TimerPhase::Waiting) => {
                Some(I18n::t(locale, "analysis-remaining-time", "waiting").to_string())
            }
            Some(TimerPhase::Finishing) => {
                Some(I18n::t(locale, "analysis-remaining-time", "finishing").to_string())
            }
            Some(TimerPhase::Reestimating) => {
                Some(I18n::t(locale, "analysis-remaining-time", "reestimating").to_string())
            }
            Some(TimerPhase::Estimated) => timer.display_remaining_ms.map(|ms| {
                I18n::format(
                    locale,
                    "analysis-remaining-time",
                    "estimated",
                    &[("duration", neondojo_i18n::format_eta(locale, ms).into())],
                )
            }),
            _ => None,
        }
    }

    /// Begins tracking a match/game job and subscribes to `watch_job_events`.
    pub fn track_match_job(&mut self, _match_id: Uuid, job: Job, cx: &mut Context<Self>) {
        let job_id = job.id;
        let active = matches!(job.status.as_str(), "queued" | "running");
        self.active_match_jobs.insert(job_id, job);
        if active {
            self.ensure_watcher(job_id, JobWatchTarget::Match, cx);
            self.poll_remaining_time(job_id, cx);
        }
    }

    pub fn track_position_job(&mut self, _position_id: Uuid, job: Job, cx: &mut Context<Self>) {
        let job_id = job.id;
        let active = matches!(job.status.as_str(), "queued" | "running");
        self.active_position_jobs.insert(job_id, job);
        if active {
            self.ensure_watcher(job_id, JobWatchTarget::PositionAnalysis, cx);
        }
    }

    pub fn track_dice_job(
        &mut self,
        _position_id: Uuid,
        engine: MatchAnalysisEngine,
        job: Job,
        cx: &mut Context<Self>,
    ) {
        let job_id = job.id;
        let active = matches!(job.status.as_str(), "queued" | "running");
        self.active_dice_jobs.insert(job_id, (engine, job));
        if active {
            self.ensure_watcher(job_id, JobWatchTarget::Dice, cx);
        }
    }

    pub(super) fn apply_job_snapshot(&mut self, job: Job, cx: &mut Context<Self>) {
        let job_id = job.id;
        let terminal = job_terminal(&job);
        if terminal {
            self.watch_tasks.remove(&job_id);
            self.reconcile_tasks.remove(&job_id);
            self.watch_last_event_ids.remove(&job_id);
            self.watch_reconnect_attempts.remove(&job_id);
            self.timing_reads.remove(&job_id);
            self.remaining.remove(&job_id);
            if self.remaining.is_empty() {
                self.countdown_task = None;
            }
        }
        if let Some(entry) = self.active_match_jobs.get_mut(&job_id) {
            *entry = job.clone();
            if let Some(mid) = job.match_uuid {
                cx.emit(AnalysisJobEvent::MatchJobUpdated {
                    match_id: mid,
                    job: job.clone(),
                });
            }
        }
        if let Some(entry) = self.active_position_jobs.get_mut(&job_id) {
            *entry = job.clone();
            if let Some(pid) = job.position_uuid {
                cx.emit(AnalysisJobEvent::PositionAnalysisJobUpdated {
                    position_id: pid,
                    job: job.clone(),
                });
            }
        }
        if let Some((engine, entry)) = self.active_dice_jobs.get_mut(&job_id) {
            let eng = *engine;
            *entry = job.clone();
            if let Some(pid) = job.position_uuid {
                cx.emit(AnalysisJobEvent::DiceJobUpdated {
                    position_id: pid,
                    engine: eng,
                    job,
                });
            }
        }
    }

    fn is_job_tracked_active(&self, job_id: Uuid) -> bool {
        let is_active = |j: &Job| matches!(j.status.as_str(), "queued" | "running");
        self.active_match_jobs.get(&job_id).is_some_and(is_active)
            || self
                .active_position_jobs
                .get(&job_id)
                .is_some_and(is_active)
            || self
                .active_dice_jobs
                .get(&job_id)
                .is_some_and(|(_, j)| is_active(j))
    }

    fn clear_missing_job(&mut self, job_id: Uuid, cx: &mut Context<Self>) {
        self.watch_tasks.remove(&job_id);
        self.reconcile_tasks.remove(&job_id);
        self.watch_last_event_ids.remove(&job_id);
        self.watch_reconnect_attempts.remove(&job_id);
        self.cancelling_jobs.remove(&job_id);
        self.active_match_jobs.remove(&job_id);
        self.active_position_jobs.remove(&job_id);
        self.active_dice_jobs.remove(&job_id);
        self.timing_reads.remove(&job_id);
        self.remaining.remove(&job_id);
        if self.remaining.is_empty() {
            self.countdown_task = None;
        }
        cx.notify();
    }

    fn watch_backend(&self, cx: &App) -> Option<Arc<dyn JobWatchBackend>> {
        #[cfg(test)]
        if let Some(backend) = &self.test_watch_backend {
            return Some(Arc::clone(backend));
        }
        cx.try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
            .map(|facade| Arc::new(facade) as Arc<dyn JobWatchBackend>)
    }

    fn poll_remaining_time(&mut self, job_id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let read = TokioBridge::read(cx, move || async move {
            facade.job_remaining_time(job_id).await
        });
        let task = cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |state, cx| {
                state.timing_reads.remove(&job_id);
                if state
                    .active_match_jobs
                    .get(&job_id)
                    .is_none_or(job_terminal)
                {
                    return;
                }
                let Ok(Ok(sample)) = result else { return };
                state
                    .remaining
                    .entry(job_id)
                    .or_default()
                    .sync_from_server(&sample);
                state.ensure_countdown_ticker(cx);
                cx.notify();
            });
        });
        self.timing_reads.insert(job_id, task);
    }

    fn ensure_watcher(&mut self, job_id: Uuid, target: JobWatchTarget, cx: &mut Context<Self>) {
        if self.watch_tasks.contains_key(&job_id) {
            return;
        }
        let Some(backend) = self.watch_backend(cx) else {
            return;
        };

        let initial = match target {
            JobWatchTarget::Match => self.active_match_jobs.get(&job_id),
            JobWatchTarget::PositionAnalysis => self.active_position_jobs.get(&job_id),
            JobWatchTarget::Dice => self.active_dice_jobs.get(&job_id).map(|(_, job)| job),
        };
        let Some(mut job) = initial.cloned() else {
            return;
        };
        self.reconcile_tasks.remove(&job_id);
        let start_after = self.watch_last_event_ids.get(&job_id).copied().unwrap_or(0);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let reader = TokioBridge::read(cx, move || async move {
            if let Ok(latest) = backend.get_job(job_id).await {
                job = latest;
                if tx.send((job.clone(), true)).is_err() || job_terminal(&job) {
                    return start_after;
                }
            }
            let Ok(stream) = backend.watch_job_events(job_id, start_after).await else {
                return start_after;
            };
            forward_job_events(job, start_after, stream, tx, || backend.get_job(job_id)).await
        });

        let gpui_task = cx.spawn(async move |this, cx| {
            while let Some((job, poll_eta)) = rx.recv().await {
                let terminal = job_terminal(&job);
                let result = this.update(cx, |state, cx| {
                    state.apply_job_snapshot(job, cx);
                    if poll_eta && !terminal && matches!(target, JobWatchTarget::Match) {
                        state.poll_remaining_time(job_id, cx);
                    }
                    cx.notify();
                });
                if result.is_err() || terminal {
                    return;
                }
            }
            let final_event_id = reader.await.ok();
            let _ = this.update(cx, |state, cx| {
                state.on_watcher_exited(job_id, target, final_event_id, cx);
            });
        });

        self.watch_tasks.insert(job_id, gpui_task);
    }

    fn on_watcher_exited(
        &mut self,
        job_id: Uuid,
        target: JobWatchTarget,
        final_event_id: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        self.watch_tasks.remove(&job_id);
        if let Some(last_id) = final_event_id {
            let prev = self.watch_last_event_ids.get(&job_id).copied().unwrap_or(0);
            if last_id > prev {
                self.watch_last_event_ids.insert(job_id, last_id);
                self.watch_reconnect_attempts.remove(&job_id);
            }
        }
        if !self.is_job_tracked_active(job_id) {
            self.watch_last_event_ids.remove(&job_id);
            self.watch_reconnect_attempts.remove(&job_id);
            cx.notify();
            return;
        }
        let Some(backend) = self.watch_backend(cx) else {
            cx.notify();
            return;
        };
        let reconcile = TokioBridge::read(cx, move || async move { backend.get_job(job_id).await });
        let task = cx.spawn(async move |this, cx| {
            let res = reconcile.await;
            let delay = this
                .update(cx, |state, cx| match res {
                    Ok(Ok(job)) => {
                        let terminal = job_terminal(&job);
                        state.apply_job_snapshot(job, cx);
                        if terminal {
                            None
                        } else {
                            if matches!(target, JobWatchTarget::Match) {
                                state.poll_remaining_time(job_id, cx);
                            }
                            let attempt = state.watch_reconnect_attempts.entry(job_id).or_insert(0);
                            *attempt = attempt.saturating_add(1);
                            cx.notify();
                            Some(watch_reconnect_backoff(*attempt))
                        }
                    }
                    Ok(Err(err)) if err.kind == ErrorKind::NotFound => {
                        state.clear_missing_job(job_id, cx);
                        None
                    }
                    Ok(Err(_)) | Err(_) => {
                        let attempt = state.watch_reconnect_attempts.entry(job_id).or_insert(0);
                        if *attempt >= MAX_TRANSIENT_RECONCILE_RETRIES {
                            state.reconcile_tasks.remove(&job_id);
                            cx.notify();
                            None
                        } else {
                            *attempt = attempt.saturating_add(1);
                            Some(watch_reconnect_backoff(*attempt))
                        }
                    }
                })
                .ok()
                .flatten();

            let Some(delay) = delay else {
                return;
            };

            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |state, cx| {
                state.reconcile_tasks.remove(&job_id);
                if state.is_job_tracked_active(job_id) {
                    state.ensure_watcher(job_id, target, cx);
                }
            });
        });
        self.reconcile_tasks.insert(job_id, task);
        cx.notify();
    }

    /// Helper to open the Recalculate Position or Recalculate Dice modal dialog.
    pub fn open_recalculate_dialog(
        &self,
        position_id: Uuid,
        kind: PositionJobKind,
        initial_engine: MatchAnalysisEngine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::i18n::current_locale;
        use crate::theme::{NeonTheme, NeonTypographyExt};
        use crate::ui::action_button::ActionButton;
        use crate::ui::modal::{ModalConfig, ModalSize, open_modal_dialog};
        use gpui_kit::{
            AppContext, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled,
            TestSupportExt, base::StyledExt, component::WindowExt, div, prelude::FluentBuilder, px,
        };

        let entity = cx.entity();
        let selection = cx.new(|_| RecalcDialogState {
            engine: initial_engine,
            preferred_plies: self.options.plies,
        });

        let title = match kind {
            PositionJobKind::Analysis => "analysis.recalculate",
            PositionJobKind::Dice => "analysis.recalculateDice",
        };
        let confirm_sel = selection.clone();
        let confirm_ent = entity.clone();
        let cfg = ModalConfig::new(crate::i18n::UiText::localized("app", title))
            .size(ModalSize::Standard)
            .on_confirm(std::rc::Rc::new(move |_, window, cx| {
                let chosen = *confirm_sel.read(cx);
                let mut started = false;
                confirm_ent.update(cx, |jobs, cx| {
                    if let Some(plies) = chosen.calculation_depth(jobs) {
                        jobs.start_position_job(position_id, kind, chosen.engine, Some(plies), cx);
                        started = true;
                    }
                });
                if started {
                    window.close_dialog(cx);
                }
                false
            }));

        let body_sel = selection.clone();
        let body_entity = entity.clone();

        open_modal_dialog(
            window,
            cx,
            cfg,
            move |_window: &mut Window, cx: &mut App| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let cur = *body_sel.read(cx);
                let jobs = body_entity.read(cx);
                let depths = jobs.allowed_plies(cur.engine);
                let selected_depth = supported_depth_or_highest(cur.preferred_plies, &depths);
                let engine_available = jobs.engine_available(cur.engine);
                let engine_selection = body_sel.clone();
                let depth_selection = body_sel.clone();

                div()
                    .id("recalc-dialog-body")
                    .test_support()
                    .v_flex()
                    .gap(px(12.0))
                    .child(
                        crate::ui::modal::dialog_card(p)
                            .gap(px(12.0))
                            .child(
                                div()
                                    .v_flex()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_label()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.muted)
                                            .child(I18n::t(locale, "profile", "engine")),
                                    )
                                    .child(engine_radios(
                                        "recalc-engine-group",
                                        EnginePurpose::Analysis,
                                        &jobs.engines,
                                        cur.engine,
                                        locale,
                                        move |&engine, _, cx| {
                                            engine_selection.update(cx, |draft, cx| {
                                                draft.engine = engine;
                                                draft.preferred_plies =
                                                    selected_depth.unwrap_or(cur.preferred_plies);
                                                cx.notify();
                                            });
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .v_flex()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_label()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.muted)
                                            .child(I18n::t(locale, "profile", "plies")),
                                    )
                                    .when_some(selected_depth, |row, depth| {
                                        row.child(
                                            depth_radios(
                                                "recalc-depth-group",
                                                locale,
                                                depths,
                                                depth,
                                                move |&plies, _, cx| {
                                                    depth_selection.update(cx, |draft, cx| {
                                                        draft.preferred_plies = plies;
                                                        cx.notify();
                                                    });
                                                },
                                            )
                                            .disabled(!engine_available),
                                        )
                                    }),
                            ),
                    )
                    .into_any_element()
            },
            Some(move |_window: &mut Window, cx: &mut App| {
                let p = NeonTheme::current_palette(cx);
                let draft = selection.clone();
                let ent = entity.clone();
                div()
                    .h_flex()
                    .gap(px(8.0))
                    .justify_end()
                    .child(
                        ActionButton::new("recalc-cancel")
                            .label(I18n::t(current_locale(cx), "profile", "cancel"))
                            .palette(p)
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                            }),
                    )
                    .child(
                        ActionButton::new("recalc-submit")
                            .label(I18n::t(current_locale(cx), "analysis-catalog", "calculate"))
                            .primary()
                            .disabled(draft.read(cx).calculation_depth(ent.read(cx)).is_none())
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                let chosen = *draft.read(cx);
                                ent.update(cx, |jobs, cx| {
                                    if let Some(plies) = chosen.calculation_depth(jobs) {
                                        jobs.start_position_job(
                                            position_id,
                                            kind,
                                            chosen.engine,
                                            Some(plies),
                                            cx,
                                        );
                                        window.close_dialog(cx);
                                    }
                                });
                            }),
                    )
                    .into_any_element()
            }),
            None,
        );
    }
}

#[derive(Debug, Clone, Copy)]
struct RecalcDialogState {
    engine: MatchAnalysisEngine,
    preferred_plies: i32,
}

impl RecalcDialogState {
    fn calculation_depth(self, jobs: &MatchAnalysisJobEntity) -> Option<i32> {
        if !jobs.engine_available(self.engine) {
            return None;
        }
        supported_depth_or_highest(self.preferred_plies, &jobs.allowed_plies(self.engine))
    }
}

fn job_terminal(job: &Job) -> bool {
    matches!(job.status.as_str(), "completed" | "failed")
}

fn event_is_terminal(event: &JobEvent) -> bool {
    matches!(event.event.as_str(), "completed" | "failed")
        || event
            .data
            .get("status")
            .and_then(|v| v.as_str())
            .is_some_and(|s| matches!(s, "completed" | "failed"))
}

/// Accumulate all progress fields off the UI thread. A quiet stream still publishes its
/// last partial update when the gate opens. Durable transitions refresh immediately.
pub(super) async fn forward_job_events<F, Fut>(
    mut job: Job,
    mut last_event_id: i64,
    mut stream: neondojo::facade::JobEventStream,
    tx: tokio::sync::mpsc::UnboundedSender<(Job, bool)>,
    mut refresh: F,
) -> i64
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<Job, DomainError>>,
{
    const PERIOD: Duration = Duration::from_millis(100);
    let mut deadline = tokio::time::Instant::now() + PERIOD;
    let mut pending = false;
    loop {
        let poll_eta = tokio::select! {
            biased;
            _ = tx.closed() => break,
            _ = tokio::time::sleep_until(deadline), if pending => false,
            event = stream.next() => {
                let Some(event) = event else {
                    if pending {
                        tokio::time::sleep_until(deadline).await;
                        let _ = tx.send((job, false));
                    }
                    break;
                };
                let is_terminal_event = event_is_terminal(&event);
                if !is_terminal_event && event.id <= last_event_id {
                    continue;
                }
                let transition = is_terminal_event
                    || event.event.contains("checkpoint")
                    || event.data.get("checkpoint").is_some()
                    || event.data.get("status").and_then(|v| v.as_str()).is_some_and(|s| s != job.status)
                    || event.data.get("completed_games").and_then(|v| v.as_i64()).is_some_and(|n| n != i64::from(job.completed_games));
                pending |= apply_job_event_progress(&mut job, &event, &mut last_event_id);
                if transition {
                    if let Ok(latest) = refresh().await { job = latest; }
                    true
                } else {
                    continue;
                }
            }
        };
        if tx.send((job.clone(), poll_eta)).is_err() || job_terminal(&job) {
            break;
        }
        pending = false;
        deadline = tokio::time::Instant::now() + PERIOD;
    }
    last_event_id
}

/// Patches a tracked [`Job`] in place from a live `JobEvent` without hitting
/// the library (`get_job`). Uses monotonic `last_event_id` filtering and never
/// drops terminal events by timestamp. Returns `true` if any visible field changed.
pub(super) fn apply_job_event_progress(
    job: &mut Job,
    event: &JobEvent,
    last_event_id: &mut i64,
) -> bool {
    let is_terminal_event = event_is_terminal(event);
    if !is_terminal_event && event.id <= *last_event_id {
        return false;
    }
    *last_event_id = (*last_event_id).max(event.id);
    let mut changed = false;
    let event_status = event
        .data
        .get("status")
        .and_then(|v| v.as_str())
        .or_else(|| {
            matches!(event.event.as_str(), "completed" | "failed").then_some(event.event.as_str())
        });
    if let Some(status) = event_status
        && job.status != status
    {
        job.status = status.to_string();
        changed = true;
    }
    if let Some(progress) = event
        .data
        .get("progress")
        .and_then(|v| v.as_i64())
        .and_then(|v| i32::try_from(v).ok())
        && job.progress != progress
    {
        job.progress = progress;
        changed = true;
    }
    if let Some(total) = event
        .data
        .get("total_games")
        .and_then(|v| v.as_i64())
        .and_then(|v| i32::try_from(v).ok())
        && job.total_games != total
    {
        job.total_games = total;
        changed = true;
    }
    if let Some(completed) = event
        .data
        .get("completed_games")
        .and_then(|v| v.as_i64())
        .and_then(|v| i32::try_from(v).ok())
        && job.completed_games != completed
    {
        job.completed_games = completed;
        changed = true;
    }
    if let Some(err) = event.data.get("error").and_then(|v| v.as_str())
        && job.error.as_deref() != Some(err)
    {
        job.error = Some(err.to_string());
        changed = true;
    }
    if changed && event.created_at > job.updated_at {
        job.updated_at = event.created_at;
    }
    changed
}

#[derive(Debug, Clone, Copy)]
enum JobWatchTarget {
    Match,
    PositionAnalysis,
    Dice,
}

impl Drop for MatchAnalysisJobEntity {
    fn drop(&mut self) {
        self.watch_tasks.clear();
        self.reconcile_tasks.clear();
        self.countdown_task = None;
    }
}

/// Formats a domain error into a localized user-facing message.
pub fn format_job_error(locale: Locale, err: &DomainError) -> String {
    format_domain_error(locale, err)
}
