//! In-process job-event and database-restore notifications wake live streams.
//! The `job_events` table owns durable replay.
use std::time::Duration;
use tokio::sync::{broadcast, watch};
use uuid::Uuid;

const RECHECK: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JobEventKind {
    Status,
    Progress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct JobNotification {
    pub(crate) job_id: Uuid,
    pub(crate) kind: JobEventKind,
}

pub(crate) struct JobNotifications {
    // None asks all streams to recheck their durable cursor.
    signals: broadcast::Sender<Option<JobNotification>>,
    restores: watch::Sender<()>,
}

impl Default for JobNotifications {
    fn default() -> Self {
        Self {
            signals: broadcast::channel(256).0,
            restores: watch::channel(()).0,
        }
    }
}

impl JobNotifications {
    pub(crate) fn subscribe(&self) -> broadcast::Receiver<Option<JobNotification>> {
        self.signals.subscribe()
    }

    pub(crate) fn subscribe_restores(&self) -> watch::Receiver<()> {
        self.restores.subscribe()
    }

    pub(crate) fn notify(&self, job_id: Uuid, kind: JobEventKind) {
        let _ = self.signals.send(Some(JobNotification { job_id, kind }));
    }

    pub(crate) fn notify_recheck(&self) {
        let _ = self.signals.send(None);
    }

    pub(crate) fn notify_restored(&self) {
        self.restores.send_replace(());
        let _ = self.signals.send(None);
    }
}

pub(crate) async fn wait(receiver: &mut broadcast::Receiver<Option<JobNotification>>, job: Uuid) {
    let relevant = async {
        // A lagged receiver also wakes and replays from its durable cursor.
        while matches!(receiver.recv().await, Ok(Some(other)) if other.job_id != job) {}
    };
    let _ = tokio::time::timeout(RECHECK, relevant).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn notify_wakes_matching_job_and_ignores_other_jobs() {
        let bus = JobNotifications::default();
        let target = Uuid::new_v4();
        let other = Uuid::new_v4();
        let mut rx = bus.subscribe();

        bus.notify(other, JobEventKind::Progress);
        bus.notify(target, JobEventKind::Status);

        tokio::time::timeout(Duration::from_millis(200), wait(&mut rx, target))
            .await
            .expect("matching job notification must wake wait()");
    }

    #[tokio::test]
    async fn recheck_and_restore_wake_all_subscribers() {
        let bus = JobNotifications::default();
        let target = Uuid::new_v4();
        let mut jobs_rx = bus.subscribe();
        let mut restore_rx = bus.subscribe_restores();

        bus.notify_recheck();
        tokio::time::timeout(Duration::from_millis(200), wait(&mut jobs_rx, target))
            .await
            .expect("recheck must wake wait()");

        bus.notify_restored();
        tokio::time::timeout(Duration::from_millis(200), restore_rx.changed())
            .await
            .expect("restore notification must wake restore subscriber")
            .unwrap();
        tokio::time::timeout(Duration::from_millis(200), wait(&mut jobs_rx, target))
            .await
            .expect("restore notification must also trigger job-event recheck");
    }
}
