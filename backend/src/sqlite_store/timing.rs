//! Opt-in timings for the store boundary. Use the submitting task's subscriber
//! even when the transaction runs on a dedicated or blocking thread.
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    time::Instant,
};
use tracing::{Dispatch, Level, dispatcher};

const TARGET: &str = "neondojo::sqlite_store::timing";

pub(super) struct Timing {
    dispatch: Dispatch,
    operation: &'static str,
    lane: &'static str,
    queued: Instant,
    started: Option<Instant>,
    outcome: &'static str,
}

impl Timing {
    pub(super) fn queued<F>(f: &F, lane: &'static str) -> Option<Self> {
        tracing::enabled!(target: TARGET, Level::DEBUG).then(|| Self {
            dispatch: dispatcher::get_default(Clone::clone),
            // Identify the Rust call site without logging SQL, arguments or error text.
            operation: std::any::type_name_of_val(f).trim_end_matches("::{{closure}}"),
            lane,
            queued: Instant::now(),
            started: None,
            outcome: "error",
        })
    }

    pub(super) fn begin(mut self) -> Self {
        self.started = Some(Instant::now());
        self
    }

    pub(super) fn success(mut self) {
        self.outcome = "ok";
    }
}

impl Drop for Timing {
    fn drop(&mut self) {
        // A cancelled queue entry or a closed pool never began a transaction.
        let Some(started) = self.started else { return };
        let transaction_us = started.elapsed().as_micros() as u64;
        let wait_us = (started - self.queued).as_micros() as u64;
        let outcome = if std::thread::panicking() {
            "panic"
        } else {
            self.outcome
        };
        // This can run after a durable commit or while unwinding a failed
        // transaction. A broken subscriber must not skip hooks or panic again.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            dispatcher::with_default(&self.dispatch, || {
                tracing::debug!(target: TARGET, operation = self.operation, lane = self.lane,
                    wait_us, transaction_us, outcome, "SQLite transaction");
            });
        }));
    }
}
