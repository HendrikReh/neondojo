use std::io::Write;
use tracing::{
    Event, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{Layer, layer::Context};

/// Pause the native test process synchronously at a restore trace point.
/// The parent must kill this process to exercise an unclean shutdown.
pub(super) struct RestorePause(pub String);

impl<S: Subscriber> Layer<S> for RestorePause {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        if event.metadata().target() != "neondojo::decision_library::restore" {
            return;
        }

        let mut phase = RestorePhase {
            expected: &self.0,
            matched: false,
        };
        event.record(&mut phase);
        if phase.matched {
            let mut output = std::io::stdout().lock();
            writeln!(output, "Restore paused at {}", self.0).expect("report restore phase");
            output.flush().expect("flush restore phase");
            drop(output);
            loop {
                std::thread::park();
            }
        }
    }
}

struct RestorePhase<'a> {
    expected: &'a str,
    matched: bool,
}

impl Visit for RestorePhase<'_> {
    fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "phase" {
            self.matched = value == self.expected;
        }
    }
}
