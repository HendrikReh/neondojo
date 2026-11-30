//! CPU admission for native evaluations. Idle sidecars and GNUbg rules
//! processes hold no permits while another engine evaluates their position.
use anyhow::{Context, Result};
use tokio::sync::{OnceCell, Semaphore, SemaphorePermit};

#[derive(Clone, Copy)]
pub(crate) enum Workload {
    Background,
    Foreground,
}

pub(crate) struct HostCpuBudget {
    capacity: u32,
    background_capacity: u32,
    foreground_reserve: u32,
    background: Semaphore,
    foreground: Semaphore,
}

impl HostCpuBudget {
    fn new(capacity: u32) -> Self {
        let capacity = capacity.max(1);
        let background_capacity = capacity.saturating_sub(2).max(1);
        let foreground_reserve = capacity.saturating_sub(background_capacity);
        Self {
            capacity,
            background_capacity,
            foreground_reserve,
            background: Semaphore::new(background_capacity as usize),
            foreground: Semaphore::new(foreground_reserve as usize),
        }
    }

    /// Reserve at least one performance core for UI/DB/Tokio on multi-core hosts
    /// (`>= 4` P-cores) so engine subprocesses never saturate every host core.
    fn host_capacity(cores: u32) -> u32 {
        if cores >= 4 {
            cores.saturating_sub(1).max(1)
        } else {
            cores.max(1)
        }
    }

    pub(crate) async fn host() -> &'static Self {
        static HOST: OnceCell<HostCpuBudget> = OnceCell::const_new();
        HOST.get_or_init(|| async {
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            if let Ok(output) = tokio::process::Command::new("/usr/sbin/sysctl")
                .args(["-n", "hw.perflevel0.physicalcpu"])
                .output()
                .await
                && output.status.success()
                && let Ok(n) = String::from_utf8_lossy(&output.stdout)
                    .trim()
                    .parse::<u32>()
                && n > 0
            {
                return Self::new(Self::host_capacity(n));
            }
            let cores = std::thread::available_parallelism()
                .ok()
                .and_then(|n| u32::try_from(n.get()).ok())
                .unwrap_or(1);
            Self::new(Self::host_capacity(cores))
        })
        .await
    }

    pub(crate) async fn acquire(&self, threads: u32, workload: Workload) -> Result<CpuPermit<'_>> {
        match workload {
            Workload::Background => {
                // Background work is always bounded to `background_capacity` and
                // never touches the dedicated foreground reserve.
                let seats = threads.clamp(1, self.background_capacity);
                let background = self
                    .background
                    .acquire_many(seats)
                    .await
                    .context("Engine CPU budget closed")?;
                Ok(CpuPermit {
                    _foreground: None,
                    _background: Some(background),
                })
            }
            Workload::Foreground => {
                let desired = threads.clamp(1, self.capacity);
                if self.foreground_reserve == 0 {
                    // Single-core host: foreground shares the sole seat.
                    let background = self
                        .background
                        .acquire_many(1)
                        .await
                        .context("Engine CPU budget closed")?;
                    return Ok(CpuPermit {
                        _foreground: None,
                        _background: Some(background),
                    });
                }
                let fg_seats = desired.min(self.foreground_reserve);
                let foreground = self
                    .foreground
                    .acquire_many(fg_seats)
                    .await
                    .context("Engine CPU budget closed")?;
                let extra = desired.saturating_sub(fg_seats);
                // Opportunistically borrow idle background seats without ever
                // queueing behind saturated background permits (prevents FIFO HOL starvation).
                let background = if extra > 0 {
                    self.background
                        .try_acquire_many(extra.min(self.background_capacity))
                        .ok()
                } else {
                    None
                };
                Ok(CpuPermit {
                    _foreground: Some(foreground),
                    _background: background,
                })
            }
        }
    }

    pub(crate) fn capacity(&self) -> u32 {
        self.capacity
    }

    pub(crate) fn background_capacity(&self) -> u32 {
        self.background_capacity
    }

    pub(crate) fn foreground_reserve(&self) -> u32 {
        self.foreground_reserve
    }

    /// Clamp a background job's thread budget to `background_capacity()`
    /// so foreground Play/Hints/Coach/GPUI retain reserved seats, while
    /// keeping at least `min_threads` when `capacity >= min_threads`.
    pub(crate) fn clamp_background_threads(&self, requested: u32, min_threads: u32) -> u32 {
        let floor = min_threads.max(1).min(self.capacity);
        let cap = self.background_capacity().max(floor);
        requested.clamp(floor, cap)
    }

    pub(crate) async fn host_parallel_threads() -> Option<i32> {
        i32::try_from(Self::host().await.capacity()).ok()
    }
}

pub(crate) struct CpuPermit<'a> {
    _foreground: Option<SemaphorePermit<'a>>,
    _background: Option<SemaphorePermit<'a>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::poll;

    #[test]
    fn host_capacity_reserves_one_core_on_multicore_hosts() {
        assert_eq!(HostCpuBudget::host_capacity(1), 1);
        assert_eq!(HostCpuBudget::host_capacity(2), 2);
        assert_eq!(HostCpuBudget::host_capacity(3), 3);
        assert_eq!(HostCpuBudget::host_capacity(4), 3);
        assert_eq!(HostCpuBudget::host_capacity(10), 9);
    }

    #[tokio::test]
    async fn background_jobs_share_capacity_and_leave_two_seats_for_play() {
        let budget = HostCpuBudget::new(10);
        let gnubg = budget.acquire(4, Workload::Background).await.unwrap();
        let sage = budget.acquire(4, Workload::Background).await.unwrap();
        let more = budget.acquire(1, Workload::Background);
        tokio::pin!(more);
        assert!(poll!(&mut more).is_pending());
        let play = budget.acquire(2, Workload::Foreground).await.unwrap();
        let next_play = budget.acquire(1, Workload::Foreground);
        tokio::pin!(next_play);
        assert!(poll!(&mut next_play).is_pending());
        drop(sage);
        let _more = more.await.unwrap();
        drop(play);
        let _next_play = next_play.await.unwrap();
        drop(gnubg);
    }

    #[tokio::test]
    async fn wide_background_profiles_never_starve_foreground_on_multicore_hosts() {
        for capacity in [2, 4, 9, 10] {
            let budget = HostCpuBudget::new(capacity);
            let wide = budget
                .acquire(capacity + 2, Workload::Background)
                .await
                .unwrap();
            // Even when background saturates its full pool, foreground requests
            // (including those asking for > foreground_reserve) are admitted immediately
            // without FIFO head-of-line blocking behind queued background work.
            let queued_bg = budget.acquire(2, Workload::Background);
            tokio::pin!(queued_bg);
            assert!(poll!(&mut queued_bg).is_pending());

            let play = budget.acquire(4, Workload::Foreground);
            tokio::pin!(play);
            assert!(poll!(&mut play).is_ready());
            drop(wide);
            let _queued_bg = queued_bg.await.unwrap();
        }
        // Single-core host has no separate foreground reserve and serializes work.
        let single = HostCpuBudget::new(1);
        let bg = single.acquire(2, Workload::Background).await.unwrap();
        let fg = single.acquire(1, Workload::Foreground);
        tokio::pin!(fg);
        assert!(poll!(&mut fg).is_pending());
        drop(bg);
        let _fg = fg.await.unwrap();
    }

    #[tokio::test]
    async fn clamped_background_rollouts_leave_foreground_reserve_on_4_and_10_core_hosts() {
        for (capacity, requested, expected_clamped) in [(4, 4, 2), (10, 9, 8), (10, 10, 8)] {
            let budget = HostCpuBudget::new(capacity);
            let clamped = budget.clamp_background_threads(requested, 2);
            assert_eq!(clamped, expected_clamped);
            assert_eq!(clamped, budget.background_capacity());
            let rollout = budget.acquire(clamped, Workload::Background).await.unwrap();
            // Foreground Play/Interactive (2 seats) must be admitted immediately.
            let play = budget.acquire(2, Workload::Foreground);
            tokio::pin!(play);
            assert!(poll!(&mut play).is_ready());
            drop(rollout);
        }
        // Respect min_threads == 2 when capacity >= 2, and 1 when capacity == 1.
        assert_eq!(HostCpuBudget::new(3).clamp_background_threads(3, 2), 2);
        assert_eq!(HostCpuBudget::new(2).clamp_background_threads(4, 2), 2);
        assert_eq!(HostCpuBudget::new(1).clamp_background_threads(2, 2), 1);
    }
}
