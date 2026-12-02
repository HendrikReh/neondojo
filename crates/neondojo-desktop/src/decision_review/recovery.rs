use super::{Operation, Review};
use crate::{i18n::current_locale, tokio_bridge::TokioBridge, ui::action_button::ActionButton};
use gpui_kit::{
    Action, AnyWindowHandle, App, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, PromptButton, PromptLevel, StatefulInteractiveElement, Styled,
    TestSupportExt, Window, div,
};
use neondojo_i18n::I18n;
use std::{path::PathBuf, time::Instant};

#[derive(Clone, PartialEq, Action)]
#[action(namespace = decision_review, no_json)]
pub struct BackupReviewTo(pub PathBuf);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = decision_review, no_json)]
pub struct RestoreReviewFrom(pub PathBuf);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = decision_review, no_json)]
pub struct ImportReviewPath(pub PathBuf);

pub(super) fn register_actions(window: AnyWindowHandle, review: &Entity<Review>, cx: &mut App) {
    let view = review.clone();
    cx.on_action(move |action: &BackupReviewTo, cx| {
        let path = action.0.clone();
        let view = view.clone();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                view.update(cx, |view, cx| view.backup_to(path, window, cx))
            });
        });
    });
    let view = review.clone();
    cx.on_action(move |action: &RestoreReviewFrom, cx| {
        let path = action.0.clone();
        let view = view.clone();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                view.update(cx, |view, cx| view.restore_from(path, window, cx))
            });
        });
    });
    let view = review.clone();
    cx.on_action(move |action: &ImportReviewPath, cx| {
        let path = action.0.clone();
        let view = view.clone();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                view.update(cx, |view, cx| {
                    if !view.dirty(cx) {
                        view.perform(Operation::Import(path), window, cx);
                    }
                })
            });
        });
    });
}

pub(super) enum RecoveryStatus {
    BackingUp,
    Restoring,
    BackedUp,
    Restored,
    Switching,
    Switched,
    Failed(String),
}

enum LibraryChange {
    Restore(PathBuf),
    SwitchPrevious,
}

impl Review {
    fn recovery_running(&self) -> bool {
        matches!(
            self.recovery,
            Some(RecoveryStatus::BackingUp | RecoveryStatus::Restoring | RecoveryStatus::Switching)
        )
    }

    fn backup_to(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        if self.recovery_running() {
            return;
        }
        self.recovery = Some(RecoveryStatus::BackingUp);
        let start = Instant::now();
        let work = TokioBridge::write(cx, move || async move { db.backup(path).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, _, cx| {
                view.recovery = Some(match result {
                    Ok(()) => {
                        tracing::info!(
                            storage = view.name,
                            operation = "backup",
                            elapsed_us = start.elapsed().as_micros() as u64,
                            "decision review"
                        );
                        RecoveryStatus::BackedUp
                    }
                    Err(error) => RecoveryStatus::Failed(format!("{error:#}")),
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn restore_from(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.change_library(LibraryChange::Restore(path), window, cx);
    }

    fn change_library(
        &mut self,
        change: LibraryChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(db) = self.db.clone() else { return };
        if self.busy || self.recovery_running() || self.dirty(cx) {
            return;
        }
        self.busy = true;
        self.error = None;
        let (operation, pending, done) = match &change {
            LibraryChange::Restore(_) => (
                "restore",
                RecoveryStatus::Restoring,
                RecoveryStatus::Restored,
            ),
            LibraryChange::SwitchPrevious => (
                "switch_previous",
                RecoveryStatus::Switching,
                RecoveryStatus::Switched,
            ),
        };
        self.recovery = Some(pending);
        let start = Instant::now();
        let work = TokioBridge::write(cx, move || async move {
            match change {
                LibraryChange::Restore(path) => db.restore(path).await,
                LibraryChange::SwitchPrevious => db.switch_previous().await,
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| {
                view.busy = false;
                view.recovery = Some(match result {
                    Ok((db, decision)) => {
                        if let Some(previous) = view.db.replace(db) {
                            TokioBridge::handle(cx).spawn_blocking(move || drop(previous));
                        }
                        view.library = super::LibraryView::new(window, cx);
                        view.decisions = super::DecisionList::default();
                        view.errors = super::ErrorSearchView::new(window, cx);
                        view.apply_decision(decision, operation, start, window, cx);
                        done
                    }
                    Err(error) => RecoveryStatus::Failed(format!("{error:#}")),
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn choose_backup(&self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let suffix = if self.name == "SQLite" {
            "neondojo-sqlite"
        } else {
            "neondojo-backup"
        };
        let name = format!(
            "NeonDojo-{}.{suffix}",
            chrono::Local::now().format("%Y-%m-%d-%H%M%S")
        );
        let picker = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(path))) = picker.await {
                let _ = this.update_in(cx, |view, window, cx| view.backup_to(path, window, cx));
            }
        })
        .detach();
    }

    fn choose_restore(&self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let label = move |key| I18n::t(locale, "decisionReview", key);
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(label("restore").into()),
        });
        let detail = label(if self.name == "SQLite" {
            "restoreSwitch"
        } else {
            "restoreReplace"
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picker.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let Ok(choice) = this.update_in(cx, |_, window, cx| {
                window.prompt(
                    PromptLevel::Warning,
                    label("restore"),
                    Some(detail),
                    &[
                        PromptButton::new(label("restoreConfirm")),
                        PromptButton::cancel(label("cancel")),
                    ],
                    cx,
                )
            }) else {
                return;
            };
            if matches!(choice.await, Ok(0)) {
                let _ = this.update_in(cx, |view, window, cx| view.restore_from(path, window, cx));
            }
        })
        .detach();
    }

    pub(super) fn recovery_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let label = |key| I18n::t(locale, "decisionReview", key);
        let unavailable = self.db.is_none() || self.recovery_running();
        let mut controls = div()
            .flex()
            .gap_2()
            .items_center()
            .child(
                ActionButton::new("review-backup")
                    .label(label("backup"))
                    .disabled(unavailable)
                    .on_click(cx.listener(|view, _, window, cx| view.choose_backup(window, cx))),
            )
            .child(
                ActionButton::new("review-restore")
                    .label(label("restore"))
                    .disabled(unavailable || self.busy || self.dirty(cx))
                    .on_click(cx.listener(|view, _, window, cx| view.choose_restore(window, cx))),
            );
        if self.db.as_ref().is_some_and(|db| db.can_switch_previous()) {
            controls = controls.child(
                ActionButton::new("review-switch-previous")
                    .label(label("switchPrevious"))
                    .disabled(unavailable || self.busy || self.dirty(cx))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.change_library(LibraryChange::SwitchPrevious, window, cx);
                    })),
            );
        }
        if let Some(status) = &self.recovery {
            let message = match status {
                RecoveryStatus::BackingUp => label("backingUp"),
                RecoveryStatus::Restoring => label("restoring"),
                RecoveryStatus::BackedUp => label("backedUp"),
                RecoveryStatus::Restored => label("restored"),
                RecoveryStatus::Switching => label("switchingLibrary"),
                RecoveryStatus::Switched => label("switchedLibrary"),
                RecoveryStatus::Failed(error) => error.as_str(),
            };
            controls = controls.child(
                div()
                    .id("review-recovery-status")
                    .test_support()
                    .role(gpui_kit::accesskit::Role::Group)
                    .aria_label(message.to_owned())
                    .child(message.to_owned()),
            );
        }
        controls
    }
}
