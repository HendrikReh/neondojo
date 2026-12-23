//! Internal Tokio <-> GPUI executor bridge.
//!
//! NeonDojo's backend (`tokio::process` and
//! `tokio::task_local! ENGINE_ACCESS`) requires a Tokio multi-threaded runtime,
//! while GPUI runs its own foreground/background executors. Routing all backend
//! futures through [`TokioBridge`] keeps the UI thread non-blocking and
//! distinguishes immediately-abortable read queries ([`ReadTask`]) from
//! non-abortable write mutations.

use crate::app_context::DesktopAppContext;
use gpui_kit::{App, Global, Task};
use neondojo::facade::BackendFacade;
use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    task::{Context as TaskContext, Poll},
    time::Duration,
};
use tokio::{
    runtime::{Handle, Runtime},
    task::{AbortHandle, JoinError},
};

/// Default graceful shutdown budget when the GPUI application exits.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

/// A backend task that panicked or was cancelled before it answered.
///
/// It has no `Display` on purpose: Tokio's text is English and names internals. Views show
/// [`format_task_interruption`](crate::i18n::format_task_interruption) instead.
#[derive(Debug)]
pub struct TaskInterrupted(#[allow(dead_code, reason = "read through Debug in the log")] JoinError);

#[cfg(test)]
impl TaskInterrupted {
    /// The error of a task that was cancelled before it answered.
    pub(crate) fn for_test() -> Self {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async {
                let task = tokio::spawn(std::future::pending::<()>());
                task.abort();
                Self(task.await.unwrap_err())
            })
    }
}

impl From<JoinError> for TaskInterrupted {
    fn from(error: JoinError) -> Self {
        Self(error)
    }
}

struct OwnedRuntime {
    runtime: Option<Runtime>,
    handle: Handle,
}

impl Drop for OwnedRuntime {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(SHUTDOWN_TIMEOUT);
        }
    }
}

/// An abortable Tokio read task bridged into GPUI.
///
/// Dropping [`ReadTask`] calls [`AbortHandle::abort`] synchronously on the
/// caller's thread without waiting for GPUI's executor to dequeue a cancelled
/// runnable, replacing browser `AbortController` guards reliably across both
/// production and headless [`gpui_kit::TestAppContext`] runs.
pub struct ReadTask<R> {
    task: Task<Result<R, TaskInterrupted>>,
    abort: AbortHandle,
}

impl<R: Send + 'static> ReadTask<R> {
    fn from_join(cx: &App, join: tokio::task::JoinHandle<R>) -> Self {
        let abort = join.abort_handle();
        let task = cx
            .background_executor()
            .spawn(async move { join.await.map_err(TaskInterrupted) });
        Self { task, abort }
    }
}

impl<R> Drop for ReadTask<R> {
    fn drop(&mut self) {
        self.abort.abort();
    }
}

impl<R: Unpin + 'static> Future for ReadTask<R> {
    type Output = Result<R, TaskInterrupted>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.task).poll(cx)
    }
}

/// Global handle to NeonDojo's multi-threaded Tokio runtime inside GPUI.
#[derive(Clone)]
pub struct TokioBridge {
    inner: Arc<OwnedRuntime>,
}

impl Global for TokioBridge {}

impl TokioBridge {
    /// Initializes a dedicated multi-threaded Tokio runtime and registers it as
    /// a GPUI [`Global`]. Safe to call once during app startup.
    pub fn init(cx: &mut App) -> anyhow::Result<()> {
        if cx.has_global::<Self>() {
            return Ok(());
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("neondojo-tokio")
            .enable_all()
            .build()?;
        let handle = runtime.handle().clone();
        cx.set_global(Self {
            inner: Arc::new(OwnedRuntime {
                runtime: Some(runtime),
                handle,
            }),
        });
        Ok(())
    }

    /// Registers an existing Tokio [`Handle`] without taking ownership of the
    /// underlying runtime (useful in tests).
    #[cfg(test)]
    pub fn init_with_handle(cx: &mut App, handle: Handle) {
        cx.set_global(Self {
            inner: Arc::new(OwnedRuntime {
                runtime: None,
                handle,
            }),
        });
    }

    #[cfg(test)]
    pub(crate) fn use_shutdown_runtime_for_test(cx: &mut App) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        Self::init_with_handle(cx, runtime.handle().clone());
        drop(runtime);
    }

    /// Returns the registered Tokio runtime [`Handle`].
    pub fn handle(cx: &App) -> Handle {
        cx.global::<Self>().inner.handle.clone()
    }

    pub(crate) fn read<F, Fut, R>(cx: &App, make: F) -> ReadTask<R>
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = R> + Send + 'static,
        R: Send + 'static,
    {
        Self::spawn_read(cx, async move { make().await })
    }

    pub(crate) fn write<F, Fut, R>(cx: &App, make: F) -> Task<Result<R, TaskInterrupted>>
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = R> + Send + 'static,
        R: Send + 'static,
    {
        Self::spawn_write(cx, async move { make().await })
    }

    /// Spawns an **abortable read query** onto the Tokio runtime.
    pub fn spawn_read<Fut, R>(cx: &App, fut: Fut) -> ReadTask<R>
    where
        Fut: Future<Output = R> + Send + 'static,
        R: Send + 'static,
    {
        ReadTask::from_join(cx, Self::handle(cx).spawn(fut))
    }

    /// Spawns a **non-abortable write mutation** onto the Tokio runtime.
    ///
    /// Dropping the returned GPUI [`Task`] detaches observation without
    /// cancelling the backend write (required for Play turns, FSRS reviews,
    /// exports, and database restores).
    pub fn spawn_write<Fut, R>(cx: &App, fut: Fut) -> Task<Result<R, TaskInterrupted>>
    where
        Fut: Future<Output = R> + Send + 'static,
        R: Send + 'static,
    {
        let join_handle = Self::handle(cx).spawn(fut);
        cx.background_executor()
            .spawn(async move { join_handle.await.map_err(TaskInterrupted) })
    }
}

pub(crate) fn spawn_facade_read<F, Fut, R>(cx: &App, op: F) -> Option<ReadTask<R>>
where
    F: FnOnce(BackendFacade) -> Fut + Send + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: Send + 'static,
{
    let facade = cx.try_global::<DesktopAppContext>()?.facade()?;
    cx.try_global::<TokioBridge>()?;
    Some(TokioBridge::read(cx, move || op(facade)))
}

pub(crate) fn spawn_facade_write<F, Fut, R>(
    cx: &App,
    op: F,
) -> Option<Task<Result<R, TaskInterrupted>>>
where
    F: FnOnce(BackendFacade) -> Fut + Send + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: Send + 'static,
{
    let facade = cx.try_global::<DesktopAppContext>()?.facade()?;
    cx.try_global::<TokioBridge>()?;
    Some(TokioBridge::write(cx, move || op(facade)))
}
