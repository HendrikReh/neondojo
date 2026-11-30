//! PostgreSQL notifications wake SSE streams. The event table owns replay.
use sqlx::{
    PgPool,
    postgres::{PgListener, PgPoolOptions},
};
use std::{sync::OnceLock, time::Duration};
use tokio::{
    sync::{broadcast, watch},
    task::JoinHandle,
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use uuid::Uuid;

const CHANNEL: &str = "neondojo_job_events";
pub(crate) const RESTORE_CHANNEL: &str = "neondojo_database_restored";
const RECHECK: Duration = Duration::from_secs(10);

pub(crate) struct JobNotifications {
    // None asks all streams to check their cursor after LISTEN connects.
    signals: broadcast::Sender<Option<Uuid>>,
    restores: watch::Sender<()>,
    task: OnceLock<JoinHandle<()>>,
}

impl Default for JobNotifications {
    fn default() -> Self {
        Self {
            signals: broadcast::channel(256).0,
            restores: watch::channel(()).0,
            task: OnceLock::new(),
        }
    }
}

impl JobNotifications {
    pub(crate) fn subscribe(
        &self,
        pool: &PgPool,
        shutdown: &CancellationToken,
        background_tasks: &TaskTracker,
    ) -> broadcast::Receiver<Option<Uuid>> {
        let receiver = self.signals.subscribe();
        self.start(pool, shutdown, background_tasks);
        receiver
    }

    pub(crate) fn subscribe_restores(
        &self,
        pool: &PgPool,
        shutdown: &CancellationToken,
        background_tasks: &TaskTracker,
    ) -> watch::Receiver<()> {
        let receiver = self.restores.subscribe();
        self.start(pool, shutdown, background_tasks);
        receiver
    }

    fn start(&self, pool: &PgPool, shutdown: &CancellationToken, background_tasks: &TaskTracker) {
        self.task.get_or_init(|| {
            let pool = pool.clone();
            let shutdown = shutdown.clone();
            let restores = self.restores.clone();
            let signals = self.signals.clone();
            background_tasks.spawn(async move {
                // A long-lived LISTEN connection must not take a request-pool slot.
                let listener_pool = PgPoolOptions::new()
                    .max_connections(1)
                    .acquire_timeout(Duration::from_secs(2))
                    .connect_lazy_with(
                        (*pool.connect_options())
                            .clone()
                            .application_name("neondojo-job-events"),
                    );
                tokio::select! {
                    _ = shutdown.cancelled() => {},
                    _ = pool.close_event() => {},
                    _ = async {
                        loop {
                            if let Err(error) = listen(&listener_pool, &signals, &restores).await {
                                tracing::warn!(%error, "Job event listener disconnected");
                            }
                            tokio::time::sleep(Duration::from_secs(1)).await;
                        }
                    } => {},
                }
                listener_pool.close().await;
            })
        });
    }
}

impl Drop for JobNotifications {
    fn drop(&mut self) {
        if let Some(task) = self.task.get() {
            task.abort();
        }
    }
}

async fn listen(
    pool: &PgPool,
    signals: &broadcast::Sender<Option<Uuid>>,
    restores: &watch::Sender<()>,
) -> sqlx::Result<()> {
    let mut listener = PgListener::connect_with(pool).await?;
    listener.eager_reconnect(false);
    listener.listen_all([CHANNEL, RESTORE_CHANNEL]).await?;
    // A restore may have committed while this connection was down.
    restores.send_replace(());
    // Replay any commits between the previous cursor query and LISTEN.
    let _ = signals.send(None);
    while let Some(notification) = listener.try_recv().await? {
        if notification.channel() == RESTORE_CHANNEL {
            restores.send_replace(());
        } else if let Ok(job) = Uuid::parse_str(notification.payload()) {
            let _ = signals.send(Some(job));
        }
    }
    Ok(())
}

pub(crate) async fn wait(receiver: &mut broadcast::Receiver<Option<Uuid>>, job: Uuid) {
    let relevant = async {
        // A lagged receiver also wakes and replays from its durable cursor.
        while matches!(receiver.recv().await, Ok(Some(other)) if other != job) {}
    };
    let _ = tokio::time::timeout(RECHECK, relevant).await;
}
