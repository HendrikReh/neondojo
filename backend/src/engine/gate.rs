//! Shared access gate coordinating ordinary engine subprocesses and exclusive benchmarks.

use std::time::Duration;

struct EngineGate {
    lock: tokio::sync::RwLock<()>,
}

impl EngineGate {
    const fn new() -> Self {
        Self {
            lock: tokio::sync::RwLock::const_new(()),
        }
    }

    async fn read_permit(&self) -> Option<tokio::sync::RwLockReadGuard<'_, ()>> {
        if ENGINE_ACCESS.try_with(|_| ()).is_ok() {
            None
        } else {
            Some(self.lock.read().await)
        }
    }

    async fn with_shared_access<F: std::future::Future>(&self, work: F) -> F::Output {
        let _permit = self.read_permit().await;
        ENGINE_ACCESS.scope((), work).await
    }

    async fn with_shared_access_timeout<F: std::future::Future>(
        &self,
        timeout: Duration,
        work: F,
    ) -> Result<F::Output, tokio::time::error::Elapsed> {
        tokio::time::timeout(timeout, self.with_shared_access(work)).await
    }

    async fn try_play_start<F: std::future::Future>(&self, work: F) -> Option<F::Output> {
        let _admission = self.lock.try_read().ok()?;
        Some(ENGINE_ACCESS.scope((), work).await)
    }

    /// Acquire exclusive benchmark access without registering a write-preferring
    /// waiter on `lock`, so active foreground Play/Hints/Coach/Probe readers
    /// are never starved while waiting for an in-flight background job to drain.
    async fn acquire_benchmark_exclusive(&self) -> tokio::sync::RwLockWriteGuard<'_, ()> {
        let mut backoff = Duration::from_millis(5);
        let max_backoff = Duration::from_millis(50);
        loop {
            if let Ok(guard) = self.lock.try_write() {
                return guard;
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(max_backoff);
        }
    }

    async fn benchmark_exclusive<F: std::future::Future>(&self, work: F) -> F::Output {
        let _exclusive = self.acquire_benchmark_exclusive().await;
        ENGINE_ACCESS.scope((), work).await
    }
}

// The functions below box `work` before anything awaits it. Otherwise each
// layer of the gate would hold its own copy of the caller's engine state.
//
// Every application-created engine subprocess shares this gate. The benchmark
// owns the writer for its entire run; its task-local scope avoids recursive reads.
static ENGINE_WORK: EngineGate = EngineGate::new();
tokio::task_local! { static ENGINE_ACCESS: (); }

pub(super) async fn engine_permit() -> Option<tokio::sync::RwLockReadGuard<'static, ()>> {
    ENGINE_WORK.read_permit().await
}

/// Acquire the ordinary shared gate before entering a timed pipeline. The task
/// scope lets nested version/export commands reuse it even if a writer queues.
pub(crate) fn with_shared_access<F: Future>(work: F) -> impl Future<Output = F::Output> {
    ENGINE_WORK.with_shared_access(Box::pin(work))
}

/// Hold admission through the entire Play startup. A pending benchmark writer
/// also rejects new sessions; nested subprocesses reuse the outer read guard.
pub(crate) fn try_play_start<F: Future>(work: F) -> impl Future<Output = Option<F::Output>> {
    ENGINE_WORK.try_play_start(Box::pin(work))
}

/// Bound a request's total time, including admission to the shared engine gate.
pub(crate) fn with_shared_access_timeout<F: Future>(
    timeout: Duration,
    work: F,
) -> impl Future<Output = Result<F::Output, tokio::time::error::Elapsed>> {
    ENGINE_WORK.with_shared_access_timeout(timeout, Box::pin(work))
}

pub(crate) fn benchmark_exclusive<F: Future>(work: F) -> impl Future<Output = F::Output> {
    ENGINE_WORK.benchmark_exclusive(Box::pin(work))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[tokio::test]
    async fn waiting_benchmark_does_not_starve_foreground_shared_access() {
        let gate = Arc::new(EngineGate::new());
        let (bg_entered_tx, bg_entered_rx) = tokio::sync::oneshot::channel();
        let (bg_release_tx, bg_release_rx) = tokio::sync::oneshot::channel();
        let bg_gate = Arc::clone(&gate);
        let background = tokio::spawn(async move {
            bg_gate
                .with_shared_access(async move {
                    bg_entered_tx.send(()).unwrap();
                    bg_release_rx.await.unwrap();
                })
                .await
        });
        bg_entered_rx.await.unwrap();

        let (bench_entered_tx, mut bench_entered_rx) = tokio::sync::oneshot::channel();
        let bench_gate = Arc::clone(&gate);
        let benchmark = tokio::spawn(async move {
            bench_gate
                .benchmark_exclusive(async move {
                    let _ = bench_entered_tx.send(());
                })
                .await
        });

        // Let the benchmark enter its non-write-preferring backoff loop.
        tokio::time::sleep(Duration::from_millis(25)).await;
        assert!(bench_entered_rx.try_recv().is_err());

        // Foreground Play/Hints/Coach/Probe shared access must succeed immediately
        // instead of blocking behind the waiting benchmark.
        let fg = gate
            .with_shared_access_timeout(Duration::from_millis(200), async { 42u32 })
            .await;
        assert_eq!(fg.expect("foreground shared access was starved"), 42);

        // Once the background job drains, the benchmark acquires exclusive access.
        bg_release_tx.send(()).unwrap();
        background.await.unwrap();
        tokio::time::timeout(Duration::from_secs(1), bench_entered_rx)
            .await
            .expect("benchmark failed to acquire exclusive gate after drain")
            .unwrap();
        benchmark.await.unwrap();
    }

    /// Uses a private gate: the process-wide gate also serves every other
    /// engine test in this binary, so a deadline on it measures their work.
    #[tokio::test]
    async fn shared_scope_waits_for_a_benchmark_and_reuses_its_permit_while_another_waits() {
        let gate = Arc::new(EngineGate::new());
        let (exclusive_tx, exclusive_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let exclusive = tokio::spawn({
            let gate = Arc::clone(&gate);
            async move {
                gate.benchmark_exclusive(async move {
                    exclusive_tx.send(()).unwrap();
                    release_rx.await.unwrap();
                })
                .await
            }
        });
        exclusive_rx.await.unwrap();

        let (started_tx, mut started_rx) = tokio::sync::oneshot::channel();
        let pipeline = tokio::spawn({
            let gate = Arc::clone(&gate);
            async move {
                let mut writer = None;
                gate.with_shared_access(async {
                    started_tx.send(()).unwrap();
                    writer = Some(tokio::spawn({
                        let gate = Arc::clone(&gate);
                        async move { gate.benchmark_exclusive(async {}).await }
                    }));
                    tokio::task::yield_now().await;
                    // Nested access reuses the outer permit instead of
                    // waiting behind the benchmark, on this gate and on the
                    // process-wide gate that engine subprocesses use.
                    assert!(gate.read_permit().await.is_none());
                    assert!(engine_permit().await.is_none());
                })
                .await;
                writer.unwrap().await.unwrap();
            }
        });

        // The pipeline must not start while the benchmark owns the gate.
        assert!(
            tokio::time::timeout(Duration::from_millis(40), &mut started_rx)
                .await
                .is_err()
        );
        release_tx.send(()).unwrap();
        exclusive.await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), pipeline)
            .await
            .expect("nested engine access must not deadlock behind a waiting benchmark")
            .unwrap();
    }
}
