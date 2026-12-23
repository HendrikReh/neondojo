//! Single-flight Play session command queue (`PlaySessionEntity`).
//!
//! Enforces strict concurrency invariants:
//! - **Abortable `InitialLoad`** via `TokioBridge::spawn_read` (`ReadTask`):
//!   an explicit `open_session` or retry replaces/aborts an in-flight read.
//! - **Non-abortable `Mutation`** via `TokioBridge::spawn_write`:
//!   never drops or cancels an in-flight move/cube/resign/pause/mode submission,
//!   and rejects any concurrent command while a mutation is locked.
//! - Atomically persists the active session ID in `LocalUiState::play_session_id`.
//! - Emits `PlaySessionEvent::SwitchedToCompetition { match_id }` when changing
//!   live mode to `PlayMode::Competition`.

use crate::app_context::DesktopAppContext;
use crate::i18n::{current_locale, format_domain_error, task_interrupted_message};
use crate::local_state::LocalUiState;
use crate::tokio_bridge::{ReadTask, TokioBridge};
use crate::workspaces::play::interruption::{
    PlayActionKind, is_resignation_declined, is_session_version_conflict,
};
use gpui_kit::{App, Context, EventEmitter, Task, Window};
use neondojo::domain_error::{DomainError, ErrorKind};
use neondojo::facade::BackendFacade;
use neondojo::play::{
    CreatePlaySession, FeedbackOperation, PlayActionRequest, PlayFeedbackRequest, PlayMode,
    PlayModeRequest, PlayReviewRequest, PlaySession,
};
use std::future::Future;
use std::path::PathBuf;
use std::rc::Rc;
use uuid::Uuid;

/// Summary of an accepted session checkpoint.
#[derive(Debug, Clone)]
pub struct AcceptedSession {
    pub session: Rc<PlaySession>,
    pub previous: Option<Rc<PlaySession>>,
    pub action: Option<PlayActionKind>,
    pub same_session: bool,
    pub same_game: bool,
    pub preserve_steps: bool,
    /// True when accepted from a load/restore rather than a live action (suppresses sounds).
    pub from_load: bool,
}

/// Structured error surfaced by [`PlaySessionEntity`].
#[derive(Debug, Clone)]
pub struct PlaySessionError {
    pub kind: ErrorKind,
    pub message: String,
    pub resignation_declined: bool,
    pub session_version_conflict: bool,
}

impl PlaySessionError {
    pub fn from_domain(locale: neondojo_i18n::Locale, err: &DomainError) -> Self {
        Self {
            kind: err.kind,
            message: format_domain_error(locale, err),
            resignation_declined: is_resignation_declined(err),
            session_version_conflict: is_session_version_conflict(err),
        }
    }

    pub fn simple(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            resignation_declined: false,
            session_version_conflict: false,
        }
    }
}

/// Events emitted by [`PlaySessionEntity`] to `PlayWorkspace`.
#[derive(Debug, Clone)]
pub enum PlaySessionEvent {
    /// Emitted immediately before replacing the session with a load.
    LoadingStarted,
    /// Emitted when a session checkpoint is accepted.
    Accepted(Box<AcceptedSession>),
    /// Emitted when a restored session was deleted (`404`) and setup should open.
    StoredSessionMissing,
    /// Emitted when live mode switches to `Competition` so Analysis invalidates cache.
    SwitchedToCompetition { match_id: Uuid },
    /// Emitted when a match in the library may have been created or updated.
    LibraryMutated,
    /// Emitted when a request fails.
    Error(PlaySessionError),
}

/// Single-flight execution slot distinguishing abortable reads from
/// non-abortable mutations.
enum InFlight {
    None,
    InitialLoad {
        _task: ReadTask<()>,
        _observer: Task<()>,
    },
    Mutation {
        action: Option<PlayActionKind>,
        _observer: Task<()>,
    },
    /// Synchronous test lock used by unit tests to verify single-flight rejection.
    #[cfg(test)]
    TestMutationLock,
}

impl InFlight {
    fn is_busy(&self) -> bool {
        !matches!(self, Self::None)
    }

    fn is_mutation(&self) -> bool {
        match self {
            Self::Mutation { .. } => true,
            #[cfg(test)]
            Self::TestMutationLock => true,
            Self::None | Self::InitialLoad { .. } => false,
        }
    }

    fn is_initial_load(&self) -> bool {
        matches!(self, Self::InitialLoad { .. })
    }
}

/// Single-flight session state and async command coordinator.
pub struct PlaySessionEntity {
    session: Option<Rc<PlaySession>>,
    in_flight: InFlight,
    generation: u64,
    error: Option<PlaySessionError>,
    needs_reload_after_conflict: bool,
    retry_session_id: Option<Uuid>,
    persist_path: Option<PathBuf>,
}

impl EventEmitter<PlaySessionEvent> for PlaySessionEntity {}

impl PlaySessionEntity {
    pub fn new(persist_path: Option<PathBuf>) -> Self {
        Self {
            session: None,
            in_flight: InFlight::None,
            generation: 0,
            error: None,
            needs_reload_after_conflict: false,
            retry_session_id: None,
            persist_path,
        }
    }

    pub fn session(&self) -> Option<&PlaySession> {
        self.session.as_deref()
    }

    /// Keep a revision alive across GPUI updates without copying its history.
    pub(super) fn snapshot(&self) -> Option<Rc<PlaySession>> {
        self.session.clone()
    }

    pub fn is_busy(&self) -> bool {
        self.in_flight.is_busy()
    }

    pub(super) fn pending_action(&self) -> Option<PlayActionKind> {
        match self.in_flight {
            InFlight::Mutation { action, .. } => action,
            _ => None,
        }
    }

    pub fn is_locked(&self) -> bool {
        self.in_flight.is_busy()
    }

    pub fn is_mutation_in_flight(&self) -> bool {
        self.in_flight.is_mutation()
    }

    pub fn is_initial_load_in_flight(&self) -> bool {
        self.in_flight.is_initial_load()
    }

    pub fn error(&self) -> Option<&PlaySessionError> {
        self.error.as_ref()
    }

    /// True when the local session version conflicted with the server and
    /// must be reloaded before continuing (Reload banner stays non-dismissible).
    pub fn requires_reload(&self) -> bool {
        self.needs_reload_after_conflict
            || self
                .error
                .as_ref()
                .is_some_and(|err| err.session_version_conflict)
    }

    pub fn clear_error(&mut self, cx: &mut Context<Self>) {
        if self.requires_reload() {
            return;
        }
        if self.error.take().is_some() {
            cx.notify();
        }
    }

    #[cfg(test)]
    pub fn inject_domain_error_for_test(
        &mut self,
        err: DomainError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_mutation_error(err, window, cx);
    }

    pub fn retry_session_id(&self) -> Option<Uuid> {
        self.retry_session_id
    }

    /// Injects a session directly (used in headless/unit tests without an open library).
    pub fn set_session_for_test(
        &mut self,
        session: PlaySession,
        preserve_steps: bool,
        cx: &mut Context<Self>,
    ) {
        self.accept_session(session, None, preserve_steps, true, cx);
    }

    /// Acquires a synthetic mutation lock for unit-testing single-flight rejection.
    #[cfg(test)]
    pub fn acquire_test_mutation_lock(&mut self) -> bool {
        if self.in_flight.is_busy() {
            return false;
        }
        self.in_flight = InFlight::TestMutationLock;
        true
    }

    /// Releases the synthetic test mutation lock.
    #[cfg(test)]
    pub fn release_test_mutation_lock(&mut self) {
        if matches!(self.in_flight, InFlight::TestMutationLock) {
            self.in_flight = InFlight::None;
        }
    }

    /// Checks whether a new mutation command can acquire the single-flight lock.
    pub fn can_start_mutation(&self) -> bool {
        !self.in_flight.is_busy()
    }

    /// Checks whether a load command can start (allowed when idle OR aborting an
    /// existing `InitialLoad`, NEVER allowed while a `Mutation` is in flight).
    pub fn can_start_load(&self) -> bool {
        !self.in_flight.is_mutation()
    }

    /// Loads a session by ID via abortable `TokioBridge::spawn_read` (`ReadTask`).
    ///
    /// If `resume == true` and the loaded session is paused, transitions to a
    /// non-abortable `TokioBridge::spawn_write` to commit `resume_play_session`.
    pub fn load_session(
        &mut self,
        session_id: Uuid,
        resume: bool,
        restoring: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_start_load() {
            return false;
        }
        let Some(_facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return false;
        };

        // Dropping any prior InFlight::InitialLoad immediately aborts its ReadTask!
        self.in_flight = InFlight::None;
        self.error = None;
        self.retry_session_id = Some(session_id);
        self.generation = self.generation.wrapping_add(1);
        cx.emit(PlaySessionEvent::LoadingStarted);

        self.spawn_abortable_load(session_id, resume, restoring, window, cx)
    }

    fn spawn_abortable_load(
        &mut self,
        session_id: Uuid,
        resume: bool,
        restoring: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return false;
        };
        let token = self.generation;
        let facade_read = facade.clone();
        let (tx, rx) = tokio::sync::oneshot::channel::<Result<PlaySession, DomainError>>();
        let read_task: ReadTask<()> = TokioBridge::read(cx, move || async move {
            let res = facade_read.get_play_session(session_id).await;
            let _ = tx.send(res);
        });

        let observer = cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = rx.await else {
                // Either a newer load replaced this ReadTask (generation moved on)
                // or the background read task panicked/cancelled unexpectedly.
                let _ = this.update_in(cx, |entity, _window, cx| {
                    if entity.generation == token {
                        entity.in_flight = InFlight::None;
                        entity.report_interruption(cx);
                    }
                });
                return;
            };
            match result {
                Ok(loaded) if resume && loaded.paused => {
                    // Transition from abortable InitialLoad to non-abortable Mutation!
                    let version = loaded.version;
                    let resume_started = this
                        .update_in(cx, |entity, window, cx| {
                            if entity.generation != token {
                                return false;
                            }
                            entity.start_resume_after_load(
                                token,
                                loaded.clone(),
                                session_id,
                                version,
                                facade,
                                window,
                                cx,
                            );
                            true
                        })
                        .unwrap_or(false);
                    let _ = resume_started;
                }
                Ok(loaded) => {
                    let _ = this.update_in(cx, |entity, _window, cx| {
                        if entity.generation != token {
                            return;
                        }
                        entity.in_flight = InFlight::None;
                        entity.accept_session(loaded, None, false, true, cx);
                    });
                }
                Err(err) => {
                    let _ = this.update_in(cx, |entity, _window, cx| {
                        if entity.generation != token {
                            return;
                        }
                        entity.in_flight = InFlight::None;
                        if restoring && err.kind == ErrorKind::NotFound {
                            entity.forget_stored_session(session_id, cx);
                            entity.retry_session_id = None;
                            entity.needs_reload_after_conflict = false;
                            entity.error = None;
                            cx.emit(PlaySessionEvent::StoredSessionMissing);
                            cx.notify();
                        } else {
                            let parsed = PlaySessionError::from_domain(current_locale(cx), &err);
                            entity.error = Some(parsed.clone());
                            cx.emit(PlaySessionEvent::Error(parsed));
                            cx.notify();
                        }
                    });
                }
            }
        });

        self.in_flight = InFlight::InitialLoad {
            _task: read_task,
            _observer: observer,
        };
        cx.notify();
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn start_resume_after_load(
        &mut self,
        token: u64,
        fallback_session: PlaySession,
        session_id: Uuid,
        version: i64,
        facade: BackendFacade,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Once resume mutation starts, use non-abortable spawn_write.
        let write_task = TokioBridge::write(cx, move || async move {
            let f = facade;
            f.resume_play_session(session_id, version).await
        });
        let observer = cx.spawn_in(window, async move |this, cx| {
            let result = write_task.await;
            let _ = this.update_in(cx, |entity, window, cx| {
                if entity.generation != token {
                    return;
                }
                entity.in_flight = InFlight::None;
                let Ok(result) = result else {
                    // Show the loaded session, still paused, so it can be resumed again.
                    entity.accept_session(fallback_session, None, false, true, cx);
                    entity.report_interruption(cx);
                    return;
                };
                match result {
                    Ok(resumed) => {
                        entity.accept_session(
                            resumed,
                            Some(PlayActionKind::Resume),
                            false,
                            true,
                            cx,
                        );
                    }
                    Err(err) => {
                        entity.accept_session(fallback_session, None, false, true, cx);
                        entity.handle_mutation_error(err, window, cx);
                    }
                }
            });
        });
        self.in_flight = InFlight::Mutation {
            action: Some(PlayActionKind::Resume),
            _observer: observer,
        };
        cx.notify();
    }

    /// Retries loading the most recently attempted or stored session.
    pub fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let stored = cx
            .try_global::<LocalUiState>()
            .and_then(|s| s.play_session_id);
        let Some(id) = self.retry_session_id.or(stored) else {
            return false;
        };
        self.load_session(id, false, false, window, cx)
    }

    /// Creates a new match session via non-abortable `TokioBridge::spawn_write`.
    pub fn create_session(
        &mut self,
        request: CreatePlaySession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.spawn_mutation(
            None,
            false,
            false,
            move |facade| async move { facade.create_play_session(request).await },
            window,
            cx,
        )
    }

    /// Executes an in-match action (`Roll`, `Move`, `Pass`, `Double`, `Take`, `Drop`,
    /// `Resign`, `ForfeitMatch`, `NextGame`, `EndSession`, `Pause`, `Resume`,
    /// `OpeningRoll`, `StartOpeningMove`) via non-abortable `TokioBridge::spawn_write`.
    #[allow(clippy::too_many_arguments)]
    pub fn perform_action(
        &mut self,
        action: PlayActionKind,
        move_index: Option<usize>,
        decision_id: Option<Uuid>,
        resign_level: Option<i32>,
        dice: Option<[i32; 2]>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(current) = self.session.as_ref() else {
            return false;
        };
        let session_id = current.id;
        let version = current.version;
        let req = PlayActionRequest {
            decision_id,
            version,
            action: action.to_backend(),
            move_index,
            resign_level,
            dice,
        };
        self.spawn_mutation(
            Some(action),
            false,
            false,
            move |facade| async move { facade.act_in_play_session(session_id, req).await },
            window,
            cx,
        )
    }

    /// Changes live `PlayMode` and/or `tutor_threshold` while **preserving uncommitted steps**
    /// (`preserve_steps = true`). Emits `SwitchedToCompetition` when entering Competition mode.
    pub fn change_mode(
        &mut self,
        play_mode: PlayMode,
        tutor_threshold: Option<f64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(current) = self.session.as_ref() else {
            return false;
        };
        let session_id = current.id;
        let version = current.version;
        let switched_to_competition =
            play_mode == PlayMode::Competition && current.play_mode != PlayMode::Competition;
        let req = PlayModeRequest {
            version,
            play_mode,
            tutor_threshold,
        };
        self.spawn_mutation(
            None,
            true,
            switched_to_competition,
            move |facade| async move { facade.change_play_mode(session_id, req).await },
            window,
            cx,
        )
    }

    /// Requests a feedback operation (`Hint`, `Reveal`, `Retry`).
    /// `Hint` preserves uncommitted checker steps (`preserve_steps = true`).
    pub fn update_feedback(
        &mut self,
        operation: FeedbackOperation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(current) = self.session.as_ref() else {
            return false;
        };
        let session_id = current.id;
        let version = current.version;
        let decision_id = current.pending_decision.as_ref().map(|d| d.id);
        let preserve_steps = matches!(operation, FeedbackOperation::Hint);
        let req = PlayFeedbackRequest {
            version,
            operation,
            decision_id,
        };
        self.spawn_mutation(
            None,
            preserve_steps,
            false,
            move |facade| async move { facade.update_play_feedback(session_id, req).await },
            window,
            cx,
        )
    }

    /// Computes/retrieves the post-game / post-match learning review via
    /// non-abortable `TokioBridge::spawn_write`.
    pub fn review_session(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(current) = self.session.as_ref() else {
            return false;
        };
        let session_id = current.id;
        let version = current.version;
        let req = PlayReviewRequest { version };
        self.spawn_mutation(
            None,
            true,
            false,
            move |facade| async move { facade.review_play_session(session_id, req).await },
            window,
            cx,
        )
    }

    /// Core single-flight non-abortable mutation runner.
    fn spawn_mutation<F, Fut>(
        &mut self,
        action: Option<PlayActionKind>,
        preserve_steps: bool,
        emit_competition_switch: bool,
        work: F,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool
    where
        F: FnOnce(BackendFacade) -> Fut + Send + 'static,
        Fut: Future<Output = Result<PlaySession, DomainError>> + Send + 'static,
    {
        if !self.can_start_mutation() {
            return false;
        }
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return false;
        };

        let write_task = TokioBridge::write(cx, move || work(facade));
        self.observe_mutation_task(
            action,
            preserve_steps,
            emit_competition_switch,
            write_task,
            window,
            cx,
        );
        true
    }

    fn observe_mutation_task(
        &mut self,
        action: Option<PlayActionKind>,
        preserve_steps: bool,
        emit_competition_switch: bool,
        write_task: Task<
            Result<Result<PlaySession, DomainError>, crate::tokio_bridge::TaskInterrupted>,
        >,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        self.generation = self.generation.wrapping_add(1);
        let token = self.generation;

        let observer = cx.spawn_in(window, async move |this, cx| {
            let result = write_task.await;
            let _ = this.update_in(cx, |entity, window, cx| {
                if entity.generation != token {
                    return;
                }
                entity.in_flight = InFlight::None;
                let Ok(result) = result else {
                    entity.report_interruption(cx);
                    return;
                };
                match result {
                    Ok(updated) => {
                        let competition_match_id = if emit_competition_switch
                            && updated.play_mode == PlayMode::Competition
                        {
                            updated.library_match_id
                        } else {
                            None
                        };
                        entity.accept_session(updated, action, preserve_steps, false, cx);
                        if let Some(match_id) = competition_match_id {
                            cx.emit(PlaySessionEvent::SwitchedToCompetition { match_id });
                        }
                    }
                    Err(err) => {
                        entity.handle_mutation_error(err, window, cx);
                    }
                }
            });
        });

        self.in_flight = InFlight::Mutation {
            action,
            _observer: observer,
        };
        cx.notify();
    }

    /// Reports a backend task that ended without a result. The caller has already released
    /// `in_flight`, so the controls work again.
    fn report_interruption(&mut self, cx: &mut Context<Self>) {
        let error = PlaySessionError::simple(
            ErrorKind::Internal,
            task_interrupted_message(current_locale(cx)),
        );
        self.error = Some(error.clone());
        cx.emit(PlaySessionEvent::Error(error));
        cx.notify();
    }

    fn handle_mutation_error(
        &mut self,
        err: DomainError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parsed = PlaySessionError::from_domain(current_locale(cx), &err);
        let version_conflict = parsed.session_version_conflict;
        if version_conflict {
            self.needs_reload_after_conflict = true;
        }
        self.error = Some(parsed.clone());
        cx.emit(PlaySessionEvent::Error(parsed));
        if version_conflict
            && let Some(id) = self
                .session
                .as_ref()
                .map(|s| s.id)
                .or(self.retry_session_id)
        {
            // Auto-reload the authoritative server state when a backend is
            // connected; if reload cannot start (or fails), the error banner
            // remains non-dismissible until a fresh session is accepted.
            let _ = self.load_session(id, false, false, window, cx);
        }
        cx.notify();
    }

    fn accept_session(
        &mut self,
        next: PlaySession,
        action: Option<PlayActionKind>,
        preserve_steps: bool,
        from_load: bool,
        cx: &mut Context<Self>,
    ) {
        let next = Rc::new(next);
        let previous = self.session.replace(Rc::clone(&next));
        let same_session = previous.as_ref().is_some_and(|p| p.id == next.id);
        let same_game =
            same_session && previous.as_ref().is_some_and(|p| p.game_no == next.game_no);
        self.error = None;
        self.needs_reload_after_conflict = false;
        self.retry_session_id = Some(next.id);
        self.persist_session_id(Some(next.id), cx);

        cx.emit(PlaySessionEvent::Accepted(Box::new(AcceptedSession {
            session: next,
            previous,
            action,
            same_session,
            same_game,
            preserve_steps,
            from_load,
        })));
        cx.emit(PlaySessionEvent::LibraryMutated);
        cx.notify();
    }

    fn persist_session_id(&self, id: Option<Uuid>, cx: &mut App) {
        let Some(mut state) = cx.try_global::<LocalUiState>().cloned() else {
            return;
        };
        if state.play_session_id == id {
            return;
        }
        state.play_session_id = id;
        let path = self
            .persist_path
            .clone()
            .unwrap_or_else(LocalUiState::default_path);
        state.save_debounced(path);
        cx.set_global(state);
    }

    fn forget_stored_session(&self, deleted_id: Uuid, cx: &mut App) {
        let matches_stored = cx
            .try_global::<LocalUiState>()
            .is_some_and(|s| s.play_session_id == Some(deleted_id));
        if matches_stored {
            self.persist_session_id(None, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext, Entity, IntoElement, Render, TestAppContext, WindowOptions, div};

    use crate::workspaces::play::history::PlayHistoryReviewState;

    #[gpui_kit::test]
    async fn interrupted_tasks_release_the_session_and_show_an_error(cx: &mut TestAppContext) {
        use crate::workspaces::play::tests::make_session;
        use neondojo::play::PlayPhase;

        let session = make_session(PlayPhase::Move, PlayMode::Coach);
        let session_id = session.id;
        let (window, _) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            crate::app_context::connect_interrupted_test_backend(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| SessionHost)
            })
            .unwrap()
        });
        // Tasks started with `spawn_in` need an entity created inside the window.
        let entity = cx
            .update_window(window, |_, _, cx| cx.new(|_| PlaySessionEntity::new(None)))
            .unwrap();
        let message =
            neondojo_i18n::I18n::t(neondojo_i18n::Locale::En, "app", "error.taskInterrupted");

        for load in [true, false] {
            cx.update_window(window, |_, window, cx| {
                entity.update(cx, |entity, cx| {
                    if load {
                        assert!(entity.load_session(session_id, false, false, window, cx));
                    } else {
                        entity.set_session_for_test(session.clone(), false, cx);
                        assert!(entity.change_mode(PlayMode::Competition, None, window, cx));
                    }
                    assert!(entity.is_busy() && entity.error().is_none());
                })
            })
            .unwrap();
            cx.run_until_parked();
            entity.read_with(cx, |entity, _| {
                assert!(!entity.is_busy());
                assert_eq!(entity.error().unwrap().message, message);
                assert_eq!(entity.session().is_some(), !load);
            });
        }
    }

    struct SessionHost;
    impl Render for SessionHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    fn history_fixture(count: usize) -> (PlaySessionEntity, PlayHistoryReviewState) {
        use crate::workspaces::play::tests::make_session;
        use neondojo::play::{PlayHistory, PlayHistorySnapshot, PlayHistorySnapshots, PlayPhase};
        let mut current = make_session(PlayPhase::Move, PlayMode::Coach);
        current.history = vec![
            PlayHistory {
                player: 0,
                dice: vec![3, 1],
                notation: "8/5 6/5".into(),
            };
            count
        ];
        let mut review = PlayHistoryReviewState::default();
        assert!(review.select(&current, 0));
        review.set_snapshots(PlayHistorySnapshots {
            session_id: current.id,
            version: current.version,
            items: (0..count)
                .map(|index| PlayHistorySnapshot {
                    index,
                    game_no: 1,
                    move_no: index as i32 + 1,
                    kind: "checker".into(),
                    before: current.position.clone(),
                    after: current.position.clone(),
                })
                .collect(),
        });
        let mut owner = PlaySessionEntity::new(None);
        owner.session = Some(Rc::new(current));
        (owner, review)
    }

    #[test]
    fn phase6_stage_shares_immutable_data_and_keeps_selection_local() {
        let (owner, mut review) = history_fixture(2);
        let stage = owner.snapshot().unwrap();
        let live = owner.session().unwrap();
        let copy = review.clone();
        assert_eq!(stage.history.as_ptr(), live.history.as_ptr());
        assert!(std::ptr::eq(
            copy.entry(Some(&stage)).unwrap(),
            review.entry(Some(live)).unwrap()
        ));
        assert!(review.select(live, 1));
        assert_eq!(copy.selected_index(Some(&stage)), Some(0));
        assert_eq!(review.selected_index(Some(live)), Some(1));
        let mut next = live.clone();
        next.version += 1;
        assert!(copy.entry(Some(&next)).is_none());
        assert!(!copy.has_cached_for(&next));
    }

    #[test]
    #[ignore = "requires a local timing run with cached history"]
    fn phase6_play_benchmark() {
        let (owner, review) = history_fixture(512);
        crate::workspaces::measure_workspace("play", 100, || (owner.snapshot(), review.clone()));
    }

    struct TestHost {
        session: Entity<PlaySessionEntity>,
    }

    impl Render for TestHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui_kit::test]
    async fn mutation_join_error_releases_single_flight_busy_lock(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.background_executor().allow_parking();
            gpui_kit::init(cx);
            TokioBridge::init(cx).unwrap();
        });

        let (window, host) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_window, cx| {
                    let session = cx.new(|_| PlaySessionEntity::new(None));
                    cx.new(|_| TestHost { session })
                })
            })
            .unwrap();
        let entity = host.read_with(cx, |host, _| host.session.clone());

        let observer = cx
            .update_window(window, |_, window, cx| {
                entity.update(cx, |ent, cx| {
                    let panicking = TokioBridge::spawn_write(cx, async move {
                        panic!("simulated play mutation panic");
                    });
                    ent.observe_mutation_task(None, false, false, panicking, window, cx);
                    assert!(ent.is_busy() && ent.is_mutation_in_flight());
                    match std::mem::replace(&mut ent.in_flight, InFlight::TestMutationLock) {
                        InFlight::Mutation { _observer, .. } => _observer,
                        _ => unreachable!("expected InFlight::Mutation"),
                    }
                })
            })
            .unwrap();

        observer.await;

        entity.read_with(cx, |ent, _| {
            assert!(!ent.is_busy());
            assert!(!ent.is_mutation_in_flight());
            assert!(ent.can_start_mutation());
        });
    }
}
