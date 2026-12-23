//! Runs a backend call while a dialog is locked and reports how it ended.

use crate::i18n::{current_locale, format_domain_error, format_task_interruption};
use crate::tokio_bridge::TaskInterrupted;
use crate::ui::modal::ModalBusyLock;
use gpui_kit::{Context, SharedString, Task, Window};
use neondojo::domain_error::{DomainError, ErrorKind};
use neondojo_i18n::Locale;
use std::future::Future;

/// Whether the edited record was changed or deleted by someone else, so reloading it helps.
pub(crate) fn is_revision_conflict(err: &DomainError) -> bool {
    matches!(err.kind, ErrorKind::Conflict | ErrorKind::NotFound)
}

/// A failed or interrupted backend call, ready to be shown.
#[derive(Debug)]
pub(crate) struct CallFailure {
    pub message: SharedString,
    /// The kind of backend error, or `None` when the call was interrupted.
    pub kind: Option<ErrorKind>,
    /// See [`is_revision_conflict`]. An interrupted call is never a conflict.
    pub revision_conflict: bool,
}

impl CallFailure {
    /// Separates the value of a backend call from the failure to show.
    pub(crate) fn check<T>(
        locale: Locale,
        result: Result<Result<T, DomainError>, TaskInterrupted>,
    ) -> Result<T, Self> {
        match result {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(err)) => Err(Self {
                message: format_domain_error(locale, &err).into(),
                kind: Some(err.kind),
                revision_conflict: is_revision_conflict(&err),
            }),
            Err(err) => Err(Self {
                message: format_task_interruption(locale, &err).into(),
                kind: None,
                revision_conflict: false,
            }),
        }
    }

    /// Puts the message where the view shows it: conflicts come with a **Reload** action.
    pub(crate) fn show(
        self,
        error: &mut Option<SharedString>,
        conflict: &mut Option<SharedString>,
    ) {
        if self.revision_conflict {
            *conflict = Some(self.message);
        } else {
            *error = Some(self.message);
        }
    }
}

impl ModalBusyLock {
    /// Locks the dialog until `task` ends, then unlocks it and passes the outcome to `finish`.
    ///
    /// The view is repainted at both points. Dropping the returned task stops observing the
    /// call and leaves the dialog locked, so keep it in the view or detach it.
    pub(crate) fn run_task<V: 'static, T: 'static>(
        &self,
        task: impl Future<Output = Result<Result<T, DomainError>, TaskInterrupted>> + 'static,
        window: &Window,
        cx: &mut Context<V>,
        finish: impl FnOnce(&mut V, Result<T, CallFailure>, &mut Window, &mut Context<V>) + 'static,
    ) -> Task<()> {
        self.set_busy_cx(true, cx);
        cx.notify();
        let busy = self.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                busy.set_busy_cx(false, cx);
                let result = CallFailure::check(current_locale(cx), result);
                finish(view, result, window, cx);
                cx.notify();
            });
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revision_conflict_recognizes_409_and_404_only() {
        assert!(is_revision_conflict(&DomainError::conflict("stale")));
        assert!(is_revision_conflict(&DomainError::missing()));
        assert!(!is_revision_conflict(&DomainError::invalid("bad input")));
    }
}
