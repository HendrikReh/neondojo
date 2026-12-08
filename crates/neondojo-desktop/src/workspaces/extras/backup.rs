//! Extras → Database Backup.
//!
//! Features:
//! - Native `cx.prompt_for_new_path` → `facade.export_backup_to_path`
//! - Native `cx.prompt_for_paths` → `facade.check_backup_path`
//! - `+`/`-`/`0` target-counts diff modal comparing backup vs `facade.backup_target_counts`
//! - `facade.restore_backup_path` handling 409 busy & 503 drain cleanly
//! - Emits [`DatabaseBackupEvent::Restored`] on successful restore so
//!   `ExtrasWorkspace` emits `WorkspaceEvent::TriggerAppReset { reason: "backup_restore" }`

use crate::app_context::DesktopAppContext;
use crate::i18n::{current_locale, format_domain_error};
use crate::shell::{AppShell, LibraryChange};
use crate::theme::{NeonTheme, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{ModalBusyLock, ModalConfig, ModalSize, open_modal_dialog};
use crate::ui::table::{
    self,
    ColumnWidth::{Fill, Fixed},
};
use crate::workspaces::extras::{spawn_facade_read, spawn_facade_write};
use chrono::Utc;
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    ParentElement, PathPromptOptions, PromptButton, PromptLevel, Render, SharedString, Styled,
    Task, TestSupportExt, WeakEntity, Window, base::StyledExt, component::WindowExt, div,
    prelude::FluentBuilder, px,
};
use neondojo::database_backup::{
    BackupCheck, BackupCompatibility, BackupContents, BackupTargetCounts,
    parse_backup_filename_timestamp,
};
use neondojo::domain_error::{DomainError, ErrorKind};
use neondojo::library::standalone_import::StandaloneImportReport;
use neondojo_i18n::{
    I18n, Locale, Param, format_datetime_medium_local, format_int, format_signed_diff,
};
use std::path::PathBuf;

/// Events emitted by [`DatabaseBackupWorkspace`] to [`super::ExtrasWorkspace`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatabaseBackupEvent {
    Restored,
    SwitchedPrevious,
    StandaloneImported,
}

/// Direction of a backup-vs-target row count difference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountDiffDirection {
    Increase,
    Decrease,
    Unchanged,
}

/// Single comparison row between backup archive and live target database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupCountDiffRow {
    pub label_key: &'static str,
    pub backup: u64,
    pub target: i64,
    pub diff: i64,
    pub direction: CountDiffDirection,
}

/// Computes the 3-row `+` / `-` / `0` diff table (`matches`, `savedPositions`,
/// `learningCards`) comparing backup contents against current live counts.
pub fn compute_backup_diff(
    contents: &BackupContents,
    target: &BackupTargetCounts,
) -> [BackupCountDiffRow; 3] {
    let row = |label_key: &'static str, backup: u64, target_val: i64| {
        let diff = (backup as i64).saturating_sub(target_val);
        let direction = if diff > 0 {
            CountDiffDirection::Increase
        } else if diff < 0 {
            CountDiffDirection::Decrease
        } else {
            CountDiffDirection::Unchanged
        };
        BackupCountDiffRow {
            label_key,
            backup,
            target: target_val,
            diff,
            direction,
        }
    };
    [
        row("matches", contents.matches, target.matches),
        row(
            "savedPositions",
            contents.saved_positions,
            target.saved_positions,
        ),
        row(
            "learningCards",
            contents.learning_cards,
            target.learning_cards,
        ),
    ]
}

/// Semantic category for restore errors so 409 busy and 503 drain surface clear guidance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreFailureKind {
    /// HTTP 409: another backup/restore or long-running background task (benchmark,
    /// engine duel, AI assessment, Anki sync) is active.
    BusyConflict(String),
    /// HTTP 503: restore drain timed out or another restore holds exclusive database lock.
    DrainUnavailable(String),
    /// Any other validation/schema/IO error.
    Other(String),
}

pub fn classify_restore_error(locale: Locale, err: &DomainError) -> RestoreFailureKind {
    let formatted = format_domain_error(locale, err);
    match err.kind {
        ErrorKind::Conflict => RestoreFailureKind::BusyConflict(formatted),
        ErrorKind::ServiceUnavailable => RestoreFailureKind::DrainUnavailable(formatted),
        _ => RestoreFailureKind::Other(formatted),
    }
}

#[derive(Debug, Clone)]
enum ExportPhase {
    Idle,
    Pending,
    Done(PathBuf),
    Error(SharedString),
}

#[derive(Debug, Clone)]
enum CheckPhase {
    Pending,
    Compatible(BackupContents),
    Incompatible(Option<BackupContents>),
    Error(SharedString),
}

#[derive(Debug, Clone)]
enum StandaloneImportPhase {
    Idle,
    Pending(PathBuf),
    Done {
        path: PathBuf,
        report: StandaloneImportReport,
    },
    Error {
        path: PathBuf,
        message: SharedString,
    },
}

#[derive(Debug, Clone)]
enum TargetCountsState {
    Loading,
    Ready(BackupTargetCounts),
    Error(SharedString),
}

/// Modal dialog entity reviewing backup contents vs live target database counts
/// and executing the destructive replace restore.
struct RestoreReviewDialog {
    path: PathBuf,
    filename: String,
    contents: BackupContents,
    target_counts: TargetCountsState,
    restoring: bool,
    restored: bool,
    restore_error: Option<RestoreFailureKind>,
    busy: ModalBusyLock,
    parent: Entity<DatabaseBackupWorkspace>,
    _counts_task: Option<Task<()>>,
    _action_task: Option<Task<()>>,
}

impl RestoreReviewDialog {
    fn new(
        path: PathBuf,
        contents: BackupContents,
        busy: ModalBusyLock,
        parent: Entity<DatabaseBackupWorkspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("backup.neondojo-sqlite")
            .to_string();
        let mut dlg = Self {
            path,
            filename,
            contents,
            target_counts: TargetCountsState::Loading,
            restoring: false,
            restored: false,
            restore_error: None,
            busy,
            parent,
            _counts_task: None,
            _action_task: None,
        };
        dlg.load_target_counts(cx);
        dlg
    }

    fn load_target_counts(&mut self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let Some(read_task) = spawn_facade_read(cx, move |facade| async move {
            facade.backup_target_counts().await
        }) else {
            return;
        };
        self.target_counts = TargetCountsState::Loading;
        cx.notify();

        self._counts_task = Some(cx.spawn(async move |this, cx| {
            let Ok(res) = read_task.await else {
                return;
            };
            let _ = this.update(cx, |dlg, cx| {
                match res {
                    Ok(counts) => dlg.target_counts = TargetCountsState::Ready(counts),
                    Err(err) => {
                        dlg.target_counts =
                            TargetCountsState::Error(format_domain_error(locale, &err).into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn can_replace(&self) -> bool {
        !self.restoring
            && !self.restored
            && matches!(self.target_counts, TargetCountsState::Ready(_))
    }

    fn request_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_replace() || self.busy.is_busy_cx(cx) {
            return;
        }
        let shell = self.parent.read(cx).shell.clone();
        let allowed = shell.map_or_else(
            || Task::ready(true),
            |shell| {
                shell
                    .update(cx, |shell, cx| {
                        shell.confirm_library_change(LibraryChange::Restore, window, cx)
                    })
                    .unwrap_or_else(|_| Task::ready(false))
            },
        );
        self.busy.set_busy_cx(true, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let allowed = allowed.await;
            let _ = this.update_in(cx, |dlg, window, cx| {
                dlg.busy.set_busy_cx(false, cx);
                if allowed {
                    dlg.execute_restore(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn execute_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_replace() {
            return;
        }
        let path = self.path.clone();
        let locale = current_locale(cx);
        let restore_guard = cx
            .try_global::<crate::app_context::DesktopAppContext>()
            .map(|ctx| ctx.restore_sync.begin_in_app_restore());
        let Some(write_task) = spawn_facade_write(cx, move |facade| async move {
            facade.restore_backup_path(&path, true).await
        }) else {
            return;
        };
        self.restoring = true;
        self.restore_error = None;
        self.busy.set_busy_cx(true, cx);
        cx.notify();

        let parent = self.parent.clone();
        self._action_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = write_task.await;
            let _ = this.update_in(cx, |dlg, window, cx| {
                dlg.restoring = false;
                match res {
                    Ok(Ok(())) => {
                        if let Some(guard) = restore_guard {
                            let _ = guard.finish(true);
                        }
                        dlg.restored = true;
                        dlg.busy.set_busy_cx(false, cx);
                        parent.update(cx, |ws, cx| ws.notify_restored(cx));
                        window.close_dialog(cx);
                    }
                    Ok(Err(err)) => {
                        let committed_externally = restore_guard.is_some_and(|g| g.finish(false));
                        dlg.busy.set_busy_cx(false, cx);
                        if committed_externally {
                            parent.update(cx, |ws, cx| ws.notify_restored(cx));
                            window.close_dialog(cx);
                        } else {
                            dlg.restore_error = Some(classify_restore_error(locale, &err));
                            cx.notify();
                        }
                    }
                    Err(err) => {
                        let committed_externally = restore_guard.is_some_and(|g| g.finish(false));
                        dlg.busy.set_busy_cx(false, cx);
                        if committed_externally {
                            parent.update(cx, |ws, cx| ws.notify_restored(cx));
                            window.close_dialog(cx);
                        } else {
                            dlg.restore_error = Some(RestoreFailureKind::Other(err.to_string()));
                            cx.notify();
                        }
                    }
                }
            });
        }));
    }
}

impl Render for RestoreReviewDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let entity = cx.entity().clone();

        let created_text = format_backup_created_at(locale, &self.contents, &self.filename);

        let diff_table = match &self.target_counts {
            TargetCountsState::Loading => div()
                .text_body()
                .text_color(p.muted)
                .child(I18n::t(locale, "database-backup", "targetLoading"))
                .into_any_element(),
            TargetCountsState::Error(msg) => {
                let ent = entity.clone();
                StatusBanner::new(
                    "backup-target-error",
                    BannerKind::Error,
                    format!(
                        "{} {msg}",
                        I18n::t(locale, "database-backup", "targetError")
                    ),
                )
                .palette(p)
                .on_retry(
                    I18n::t(locale, "database-backup", "targetRetry"),
                    move |_, _, cx| {
                        ent.update(cx, |dlg, cx| dlg.load_target_counts(cx));
                    },
                )
                .into_any_element()
            }
            TargetCountsState::Ready(target) => {
                let rows = compute_backup_diff(&self.contents, target);
                let columns = [
                    (Fill(0.), I18n::t(locale, "database-backup", "contents")),
                    (
                        Fixed(90.),
                        I18n::t(locale, "database-backup", "backupColumn"),
                    ),
                    (
                        Fixed(120.),
                        I18n::t(locale, "database-backup", "targetColumn"),
                    ),
                    (
                        Fixed(90.),
                        I18n::t(locale, "database-backup", "differenceColumn"),
                    ),
                ];
                table::summary(
                    table::Layout::new("backup-difference", cx),
                    I18n::t(locale, "database-backup", "differenceColumn"),
                    p,
                    columns,
                    rows.into_iter().map(|row| {
                        let color = match row.direction {
                            CountDiffDirection::Increase => p.success_text,
                            CountDiffDirection::Decrease => p.danger_text,
                            CountDiffDirection::Unchanged => p.muted,
                        };
                        let name = I18n::t(locale, "database-backup", row.label_key);
                        (
                            [
                                table::SortKey::text(name),
                                table::SortKey::number(row.backup as f64),
                                table::SortKey::number(row.target as f64),
                                table::SortKey::number(row.diff as f64),
                            ],
                            [
                                div().font_weight(FontWeight::MEDIUM).child(name),
                                div()
                                    .tabular_nums()
                                    .child(format_int(locale, row.backup as i64)),
                                div().tabular_nums().child(format_int(locale, row.target)),
                                div()
                                    .tabular_nums()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color)
                                    .child(format_signed_diff(locale, row.diff)),
                            ],
                        )
                    }),
                )
                .into_any_element()
            }
        };

        div()
            .v_flex()
            .gap(px(10.0))
            .when(self.restoring, |this| {
                this.child(
                    StatusBanner::new(
                        "backup-restoring-status",
                        BannerKind::Info,
                        I18n::t(locale, "database-backup", "restoring"),
                    )
                    .palette(p),
                )
            })
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .text_body()
                    .child(div().text_color(p.muted).child(I18n::t(
                        locale,
                        "database-backup",
                        "file",
                    )))
                    .child(
                        div()
                            .mono_font()
                            .text_color(p.text)
                            .child(self.filename.clone()),
                    ),
            )
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .text_body()
                    .child(div().text_color(p.muted).child(I18n::t(
                        locale,
                        "database-backup",
                        "createdAt",
                    )))
                    .child(div().text_color(p.text).child(created_text)),
            )
            .child(diff_table)
            .child(
                StatusBanner::new(
                    "backup-confirm-warning",
                    BannerKind::Warning,
                    I18n::t(locale, "database-backup", "warning"),
                )
                .palette(p),
            )
            .child(div().text_meta().text_color(p.muted).child(format!(
                "{} {}",
                I18n::t(locale, "database-backup", "compatible"),
                I18n::t(locale, "database-backup", "validation")
            )))
            .when_some(self.restore_error.clone(), |this, err| {
                let (kind, msg) = match err {
                    RestoreFailureKind::BusyConflict(m) => (BannerKind::Warning, m),
                    RestoreFailureKind::DrainUnavailable(m) => (BannerKind::Warning, m),
                    RestoreFailureKind::Other(m) => (BannerKind::Error, m),
                };
                this.child(StatusBanner::new("backup-restore-error", kind, msg).palette(p))
            })
    }
}

fn format_backup_created_at(locale: Locale, contents: &BackupContents, filename: &str) -> String {
    if let Some(dt) = contents.created_at {
        return format_datetime_medium_local(locale, dt);
    }
    if let Some(dt) = parse_backup_filename_timestamp(filename) {
        return format!(
            "{} ({})",
            format_datetime_medium_local(locale, dt),
            I18n::t(locale, "database-backup", "dateFromFilename")
        );
    }
    I18n::t(locale, "database-backup", "missingDate").to_string()
}

/// Formats summary count chips for a completed [`StandaloneImportReport`].
pub fn format_standalone_import_counts(
    locale: Locale,
    report: &StandaloneImportReport,
) -> Vec<String> {
    let format_item = |label_key: &str, imported: u64, skipped: u64| {
        let label = I18n::t(locale, "database-backup", label_key);
        let imported_str = format_int(locale, imported as i64);
        if skipped > 0 {
            let skipped_str = I18n::format(
                locale,
                "database-backup",
                "standaloneSkippedCount",
                &[("count", Param::from(skipped as i64))],
            );
            format!("{label}: {imported_str} ({skipped_str})")
        } else {
            format!("{label}: {imported_str}")
        }
    };

    let mut items = vec![format_item(
        "matches",
        report.matches_imported,
        report.matches_skipped,
    )];
    if report.retained_hosts_imported > 0 || report.retained_hosts_skipped > 0 {
        items.push(format_item(
            "standaloneRetainedHosts",
            report.retained_hosts_imported,
            report.retained_hosts_skipped,
        ));
    }
    items.push(format_item(
        "standaloneNotes",
        report.notes_imported,
        report.notes_skipped,
    ));
    items.push(format_item(
        "savedPositions",
        report.saved_positions_imported,
        report.saved_positions_skipped,
    ));
    items.push(format_item(
        "standalonePracticeAttempts",
        report.practice_attempts_imported,
        report.practice_attempts_skipped,
    ));
    items
}

/// Complete GPUI Database Backup sub-workspace.
pub struct DatabaseBackupWorkspace {
    shell: Option<WeakEntity<AppShell>>,
    visible: bool,
    export_phase: ExportPhase,
    selected_file: Option<PathBuf>,
    check_phase: Option<CheckPhase>,
    restored_notice: bool,
    previous_generation: Option<PathBuf>,
    switching_previous: bool,
    previous_error: Option<SharedString>,
    _previous_task: Option<Task<()>>,
    standalone_import_phase: StandaloneImportPhase,
    _task: Option<Task<()>>,
    _standalone_task: Option<Task<()>>,
}

impl DatabaseBackupWorkspace {
    pub fn new(shell: Option<WeakEntity<AppShell>>, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<DesktopAppContext>(|workspace, cx| {
            if workspace.visible && !workspace.switching_previous {
                workspace.load_previous_generation(cx);
            }
        })
        .detach();
        Self {
            shell,
            visible: false,
            export_phase: ExportPhase::Idle,
            selected_file: None,
            check_phase: None,
            restored_notice: false,
            previous_generation: None,
            switching_previous: false,
            previous_error: None,
            _previous_task: None,
            standalone_import_phase: StandaloneImportPhase::Idle,
            _task: None,
            _standalone_task: None,
        }
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if visible && !self.visible {
            self.load_previous_generation(cx);
        }
        self.visible = visible;
    }

    fn load_previous_generation(&mut self, cx: &mut Context<Self>) {
        let Some(read) = spawn_facade_read(cx, |facade| async move {
            facade.previous_library_generation().await
        }) else {
            self.previous_generation = None;
            cx.notify();
            return;
        };
        self._previous_task = Some(cx.spawn(async move |this, cx| {
            if let Ok(Ok(previous)) = read.await {
                let _ = this.update(cx, |workspace, cx| {
                    workspace.previous_generation = previous;
                    cx.notify();
                });
            }
        }));
    }

    fn confirm_switch_previous(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(previous) = self.previous_generation.clone() else {
            return;
        };
        if self.switching_previous || window.has_active_dialog(cx) {
            return;
        }
        self.switching_previous = true;
        self.previous_error = None;
        cx.notify();
        let locale = current_locale(cx);
        let text = |key| I18n::t(locale, "database-backup", key);
        let choice = window.prompt(
            PromptLevel::Warning,
            text("previousConfirm"),
            Some(text("previousHelp")),
            &[
                PromptButton::new(text("previousSwitch")),
                PromptButton::cancel(text("cancel")),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let allowed = if choice.await == Ok(0) {
                this.update_in(cx, |workspace, window, cx| {
                    workspace.shell.as_ref().map_or_else(
                        || Task::ready(true),
                        |shell| {
                            shell
                                .update(cx, |shell, cx| {
                                    shell.confirm_library_change(LibraryChange::Switch, window, cx)
                                })
                                .unwrap_or_else(|_| Task::ready(false))
                        },
                    )
                })
                .ok()
            } else {
                None
            };
            let allowed = match allowed {
                Some(allowed) => allowed.await,
                None => false,
            };
            let _ = this.update_in(cx, |workspace, _, cx| {
                if allowed {
                    workspace.switch_previous(previous, cx);
                } else {
                    workspace.switching_previous = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn switch_previous(&mut self, previous: PathBuf, cx: &mut Context<Self>) {
        let restore_guard = cx
            .try_global::<DesktopAppContext>()
            .map(|ctx| ctx.restore_sync.begin_in_app_restore());
        let Some(write) = spawn_facade_write(cx, move |facade| async move {
            facade.switch_previous_library_generation(&previous).await
        }) else {
            self.switching_previous = false;
            self.previous_error = Some(
                format_domain_error(current_locale(cx), &DomainError::restore_in_progress()).into(),
            );
            cx.notify();
            return;
        };
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = write.await;
            let succeeded = matches!(result, Ok(Ok(())));
            let observed = restore_guard.is_some_and(|guard| guard.finish(succeeded));
            let _ = this.update(cx, |workspace, cx| {
                workspace.switching_previous = false;
                match result {
                    Ok(Ok(())) => {
                        workspace.load_previous_generation(cx);
                        cx.emit(DatabaseBackupEvent::SwitchedPrevious);
                    }
                    _ if observed => workspace.notify_restored(cx),
                    Ok(Err(error)) => {
                        workspace.previous_error =
                            Some(format_domain_error(current_locale(cx), &error).into());
                        workspace.load_previous_generation(cx);
                    }
                    Err(error) => workspace.previous_error = Some(error.to_string().into()),
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn notify_restored(&mut self, cx: &mut Context<Self>) {
        self.restored_notice = true;
        self.selected_file = None;
        self.check_phase = None;
        cx.emit(DatabaseBackupEvent::Restored);
        cx.notify();
    }

    fn export_backup(&mut self, cx: &mut Context<Self>) {
        if matches!(self.export_phase, ExportPhase::Pending) {
            return;
        }
        let locale = current_locale(cx);
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let extension = "neondojo-sqlite";
        let suggested = format!(
            "neondojo-{}.{extension}",
            Utc::now().format("%Y-%m-%d-%H%M%S")
        );
        let prompt = cx.prompt_for_new_path(&dir, Some(&suggested));

        self._task = Some(cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(dest_path))) = prompt.await else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                ws.export_phase = ExportPhase::Pending;
                cx.notify();
            });
            let dest_for_task = dest_path.clone();
            let write_task = cx.update(|cx| {
                spawn_facade_write(cx, move |facade| async move {
                    facade.export_backup_to_path(&dest_for_task).await
                })
            });
            let Some(write_task) = write_task else {
                return;
            };
            let res = write_task.await;
            let _ = this.update(cx, |ws, cx| {
                match res {
                    Ok(Ok(saved_path)) => ws.export_phase = ExportPhase::Done(saved_path),
                    Ok(Err(err)) => {
                        ws.export_phase =
                            ExportPhase::Error(format_domain_error(locale, &err).into());
                    }
                    Err(err) => {
                        ws.export_phase = ExportPhase::Error(err.to_string().into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn choose_and_check_backup(&mut self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(I18n::t(locale, "database-backup", "chooseFile").into()),
        });

        self._task = Some(cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                ws.check_path(path, cx);
            });
        }));
    }

    fn check_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        self.selected_file = Some(path.clone());
        self.check_phase = Some(CheckPhase::Pending);
        self.restored_notice = false;
        cx.notify();

        let Some(read_task) = spawn_facade_read(cx, move |facade| async move {
            facade.check_backup_path(&path).await
        }) else {
            return;
        };

        self._task = Some(cx.spawn(async move |this, cx| {
            let Ok(res) = read_task.await else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                match res {
                    Ok(BackupCheck {
                        status: BackupCompatibility::Compatible,
                        contents: Some(contents),
                    }) => {
                        ws.check_phase = Some(CheckPhase::Compatible(contents));
                    }
                    Ok(BackupCheck {
                        status: BackupCompatibility::IncompatibleSchema,
                        contents,
                    }) => {
                        ws.check_phase = Some(CheckPhase::Incompatible(contents));
                    }
                    Ok(_) => {
                        ws.check_phase = Some(CheckPhase::Error(
                            I18n::t(locale, "app", "error.invalidResponse").into(),
                        ));
                    }
                    Err(err) => {
                        ws.check_phase =
                            Some(CheckPhase::Error(format_domain_error(locale, &err).into()));
                    }
                }
                cx.notify();
            });
        }));
    }

    fn open_review_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(path), Some(CheckPhase::Compatible(contents))) =
            (self.selected_file.clone(), self.check_phase.clone())
        else {
            return;
        };
        let locale = current_locale(cx);
        let busy = ModalBusyLock::new_entity(false, cx);
        let parent = cx.entity().clone();
        let dlg = cx.new(|cx| RestoreReviewDialog::new(path, contents, busy.clone(), parent, cx));
        let body_dlg = dlg.clone();
        let footer_dlg = dlg;

        open_modal_dialog(
            window,
            cx,
            ModalConfig::new(I18n::t(locale, "database-backup", "review"))
                .size(ModalSize::Wide)
                .busy_lock(busy),
            move |_: &mut Window, _: &mut App| body_dlg.clone().into_any_element(),
            Some(move |_: &mut Window, cx: &mut App| {
                let p = NeonTheme::current_palette(cx);
                let loc = current_locale(cx);
                let state = footer_dlg.read(cx);
                let can_replace = state.can_replace();
                let busy = state.busy.is_busy_cx(cx);
                let replace_dlg = footer_dlg.clone();
                div()
                    .h_flex()
                    .gap(px(8.0))
                    .child(
                        ActionButton::new("backup-modal-cancel")
                            .icon(ActionIconName::Cancel)
                            .label(I18n::t(loc, "database-backup", "cancel"))
                            .disabled(busy)
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("backup-modal-replace")
                            .icon(ActionIconName::Import)
                            .label(I18n::t(loc, "database-backup", "replace"))
                            .danger_solid()
                            .disabled(busy || !can_replace)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                replace_dlg.update(cx, |d, cx| d.request_restore(window, cx));
                            }),
                    )
                    .into_any_element()
            }),
            None,
        );
    }

    fn choose_and_import_standalone_library(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.standalone_import_phase,
            StandaloneImportPhase::Pending(_)
        ) {
            return;
        }
        let locale = current_locale(cx);
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(I18n::t(locale, "database-backup", "standaloneChooseFile").into()),
        });

        self._standalone_task = Some(cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                ws.import_standalone_path(path, cx);
            });
        }));
    }

    pub(crate) fn import_standalone_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if matches!(
            self.standalone_import_phase,
            StandaloneImportPhase::Pending(_)
        ) {
            return;
        }
        let locale = current_locale(cx);
        self.standalone_import_phase = StandaloneImportPhase::Pending(path.clone());
        self.restored_notice = false;
        cx.notify();

        let path_for_task = path.clone();
        let Some(write_task) = spawn_facade_write(cx, move |facade| async move {
            facade
                .import_standalone_library_path(&path_for_task, None)
                .await
        }) else {
            self.standalone_import_phase = StandaloneImportPhase::Error {
                path,
                message: I18n::t(locale, "database-backup", "standaloneImportFailure").into(),
            };
            cx.notify();
            return;
        };

        self._standalone_task = Some(cx.spawn(async move |this, cx| {
            let res = write_task.await;
            let _ = this.update(cx, |ws, cx| {
                match res {
                    Ok(Ok(report)) => {
                        let imported_any = report.imported_any();
                        ws.standalone_import_phase = StandaloneImportPhase::Done { path, report };
                        if imported_any {
                            cx.emit(DatabaseBackupEvent::StandaloneImported);
                        }
                    }
                    Ok(Err(err)) => {
                        ws.standalone_import_phase = StandaloneImportPhase::Error {
                            path,
                            message: format!(
                                "{} {}",
                                I18n::t(locale, "database-backup", "standaloneImportFailure"),
                                format_domain_error(locale, &err)
                            )
                            .into(),
                        };
                    }
                    Err(err) => {
                        ws.standalone_import_phase = StandaloneImportPhase::Error {
                            path,
                            message: format!(
                                "{} {err}",
                                I18n::t(locale, "database-backup", "standaloneImportFailure")
                            )
                            .into(),
                        };
                    }
                }
                cx.notify();
            });
        }));
    }
}

impl EventEmitter<DatabaseBackupEvent> for DatabaseBackupWorkspace {}

fn restore_guidance(locale: Locale) -> &'static str {
    I18n::t(locale, "database-backup", "importHelpSqlite")
}

impl Render for DatabaseBackupWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let entity = cx.entity().clone();

        let exporting = matches!(self.export_phase, ExportPhase::Pending);
        let checking = matches!(self.check_phase, Some(CheckPhase::Pending));
        let importing_standalone = matches!(
            self.standalone_import_phase,
            StandaloneImportPhase::Pending(_)
        );
        let busy = exporting || checking || importing_standalone || self.switching_previous;
        let on_sqlite_library = cx
            .try_global::<crate::app_context::DesktopAppContext>()
            .is_some_and(|ctx| ctx.connection.is_connected());
        let compatible = matches!(self.check_phase, Some(CheckPhase::Compatible(_)));
        let filename = self
            .selected_file
            .as_ref()
            .and_then(|f| f.file_name().and_then(|n| n.to_str()))
            .map(str::to_string);
        let standalone_filename = match &self.standalone_import_phase {
            StandaloneImportPhase::Idle => None,
            StandaloneImportPhase::Pending(path)
            | StandaloneImportPhase::Done { path, .. }
            | StandaloneImportPhase::Error { path, .. } => path
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_string),
        };
        let contents = match &self.check_phase {
            Some(CheckPhase::Compatible(c)) => Some(c),
            Some(CheckPhase::Incompatible(c)) => c.as_ref(),
            _ => None,
        };

        let export_ent = entity.clone();
        let choose_ent = entity.clone();
        let retry_ent = entity.clone();
        let review_ent = entity.clone();
        let standalone_ent = entity.clone();

        div()
            .id("database-backup-workspace")
            .test_support()
            .v_flex()
            .gap(px(16.0))
            .max_w(px(820.0))
            .when(self.restored_notice, |this| {
                this.child(
                    StatusBanner::new(
                        "backup-restored-banner",
                        BannerKind::Success,
                        I18n::t(locale, "database-backup", "done"),
                    )
                    .palette(p),
                )
            })
            // Export panel
            .child(
                div()
                    .v_flex()
                    .gap(px(10.0))
                    .p(px(16.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .v_flex()
                                    .gap(px(4.0))
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().text_panel().text_color(p.text).child(I18n::t(
                                        locale,
                                        "database-backup",
                                        "exportTitle",
                                    )))
                                    .child(div().text_body().text_color(p.muted).child(I18n::t(
                                        locale,
                                        "database-backup",
                                        "exportHelp",
                                    ))),
                            )
                            .child(
                                ActionButton::new("backup-export-btn")
                                    .icon(ActionIconName::Export)
                                    .label(I18n::t(locale, "database-backup", "exportTitle"))
                                    .disabled(busy)
                                    .palette(p)
                                    .on_click(move |_, _, cx| {
                                        export_ent.update(cx, |ws, cx| ws.export_backup(cx));
                                    }),
                            ),
                    )
                    .child(match &self.export_phase {
                        ExportPhase::Idle => div().into_any_element(),
                        ExportPhase::Pending => div()
                            .text_meta()
                            .text_color(p.muted)
                            .child(I18n::t(locale, "database-backup", "exporting"))
                            .into_any_element(),
                        ExportPhase::Done(path) => StatusBanner::new(
                            "backup-export-done",
                            BannerKind::Success,
                            format!(
                                "{} ({})",
                                I18n::t(locale, "database-backup", "exported"),
                                path.display()
                            ),
                        )
                        .palette(p)
                        .into_any_element(),
                        ExportPhase::Error(msg) => {
                            StatusBanner::new("backup-export-error", BannerKind::Error, msg.clone())
                                .palette(p)
                                .into_any_element()
                        }
                    }),
            )
            // Restore panel
            .child(
                div()
                    .v_flex()
                    .gap(px(10.0))
                    .p(px(16.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .child(div().text_panel().text_color(p.text).child(I18n::t(
                        locale,
                        "database-backup",
                        "importTitle",
                    )))
                    .child(
                        div()
                            .text_body()
                            .text_color(p.muted)
                            .child(restore_guidance(locale)),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                ActionButton::new("backup-choose-file-btn")
                                    .icon(ActionIconName::Open)
                                    .label(I18n::t(locale, "database-backup", "chooseFile"))
                                    .disabled(busy)
                                    .palette(p)
                                    .on_click(move |_, _, cx| {
                                        choose_ent
                                            .update(cx, |ws, cx| ws.choose_and_check_backup(cx));
                                    }),
                            )
                            .child(
                                div()
                                    .text_body()
                                    .text_color(if filename.is_some() { p.text } else { p.muted })
                                    .child(filename.clone().unwrap_or_else(|| {
                                        I18n::t(locale, "database-backup", "noFile").to_string()
                                    })),
                            ),
                    )
                    .when(checking, |this| {
                        this.child(div().text_meta().text_color(p.muted).child(I18n::t(
                            locale,
                            "database-backup",
                            "checking",
                        )))
                    })
                    .when(compatible, |this| {
                        this.child(
                            StatusBanner::new(
                                "backup-compatible",
                                BannerKind::Success,
                                I18n::t(locale, "database-backup", "compatible"),
                            )
                            .palette(p),
                        )
                    })
                    .when(
                        matches!(self.check_phase, Some(CheckPhase::Incompatible(_))),
                        |this| {
                            this.child(
                                StatusBanner::new(
                                    "backup-incompatible",
                                    BannerKind::Error,
                                    I18n::t(locale, "database-backup", "incompatible"),
                                )
                                .palette(p),
                            )
                        },
                    )
                    .when_some(contents, |this, c| {
                        let fname = filename.as_deref().unwrap_or("");
                        this.child(
                            div()
                                .h_flex()
                                .gap(px(16.0))
                                .flex_wrap()
                                .p(px(10.0))
                                .rounded(px(6.0))
                                .bg(p.surface_alt)
                                .text_table()
                                .child(format!(
                                    "{}: {}",
                                    I18n::t(locale, "database-backup", "createdAt"),
                                    format_backup_created_at(locale, c, fname)
                                ))
                                .child(format!(
                                    "{}: {}",
                                    I18n::t(locale, "database-backup", "matches"),
                                    format_int(locale, c.matches as i64)
                                ))
                                .child(format!(
                                    "{}: {}",
                                    I18n::t(locale, "database-backup", "savedPositions"),
                                    format_int(locale, c.saved_positions as i64)
                                ))
                                .child(format!(
                                    "{}: {}",
                                    I18n::t(locale, "database-backup", "learningCards"),
                                    format_int(locale, c.learning_cards as i64)
                                )),
                        )
                    })
                    .when_some(
                        match &self.check_phase {
                            Some(CheckPhase::Error(msg)) => Some(msg.clone()),
                            _ => None,
                        },
                        |this, msg| {
                            let selected = self.selected_file.clone();
                            this.child(
                                StatusBanner::new(
                                    "backup-check-error",
                                    BannerKind::Error,
                                    format!(
                                        "{} {msg}",
                                        I18n::t(locale, "database-backup", "checkFailure")
                                    ),
                                )
                                .palette(p)
                                .on_retry(
                                    I18n::t(locale, "database-backup", "checkRetry"),
                                    move |_, _, cx| {
                                        if let Some(p) = selected.clone() {
                                            retry_ent.update(cx, |ws, cx| ws.check_path(p, cx));
                                        }
                                    },
                                ),
                            )
                        },
                    )
                    .when(compatible, |this| {
                        this.child(
                            div().pt(px(8.0)).border_t_1().border_color(p.border).child(
                                ActionButton::new("backup-review-btn")
                                    .icon(ActionIconName::Import)
                                    .label(I18n::t(locale, "database-backup", "review"))
                                    .primary()
                                    .disabled(busy)
                                    .palette(p)
                                    .on_click(move |_, window, cx| {
                                        review_ent
                                            .update(cx, |ws, cx| ws.open_review_dialog(window, cx));
                                    }),
                            ),
                        )
                    }),
            )
            .when(
                on_sqlite_library && self.previous_generation.is_some(),
                |this| {
                    this.child(
                        ActionButton::new("backup-switch-previous")
                            .label(I18n::t(
                                locale,
                                "database-backup",
                                if self.switching_previous {
                                    "previousSwitching"
                                } else {
                                    "previousSwitch"
                                },
                            ))
                            .disabled(busy)
                            .palette(p)
                            .on_click(cx.listener(|workspace, _, window, cx| {
                                workspace.confirm_switch_previous(window, cx)
                            })),
                    )
                },
            )
            .when_some(self.previous_error.clone(), |this, error| {
                this.child(
                    StatusBanner::new("backup-switch-previous-error", BannerKind::Error, error)
                        .palette(p),
                )
            })
            // Standalone library import panel (available on SQLite main library)
            .when(on_sqlite_library, |this| {
                this.child(
                    div()
                        .id("backup-standalone-import-panel")
                        .test_support()
                        .v_flex()
                        .gap(px(10.0))
                        .p(px(16.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.surface)
                        .child(div().text_panel().text_color(p.text).child(I18n::t(
                            locale,
                            "database-backup",
                            "standaloneImportTitle",
                        )))
                        .child(div().text_body().text_color(p.muted).child(I18n::t(
                            locale,
                            "database-backup",
                            "standaloneImportHelp",
                        )))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap(px(12.0))
                                .child(
                                    ActionButton::new("backup-standalone-choose-btn")
                                        .icon(ActionIconName::Import)
                                        .label(I18n::t(
                                            locale,
                                            "database-backup",
                                            "standaloneChooseFile",
                                        ))
                                        .disabled(busy)
                                        .palette(p)
                                        .on_click(move |_, _, cx| {
                                            standalone_ent.update(cx, |ws, cx| {
                                                ws.choose_and_import_standalone_library(cx)
                                            });
                                        }),
                                )
                                .child(
                                    div()
                                        .text_body()
                                        .text_color(if standalone_filename.is_some() {
                                            p.text
                                        } else {
                                            p.muted
                                        })
                                        .child(standalone_filename.clone().unwrap_or_else(|| {
                                            I18n::t(locale, "database-backup", "noFile").to_string()
                                        })),
                                ),
                        )
                        .child(match &self.standalone_import_phase {
                            StandaloneImportPhase::Idle => div().into_any_element(),
                            StandaloneImportPhase::Pending(_) => div()
                                .id("backup-standalone-pending")
                                .test_support()
                                .text_meta()
                                .text_color(p.muted)
                                .child(I18n::t(locale, "database-backup", "standaloneImporting"))
                                .into_any_element(),
                            StandaloneImportPhase::Done { report, .. } => {
                                let banner_text = if report.imported_any() {
                                    I18n::t(locale, "database-backup", "standaloneDone")
                                } else {
                                    I18n::t(locale, "database-backup", "standaloneNothingNew")
                                };
                                let counts = format_standalone_import_counts(locale, report);
                                let skipped_cube_msg =
                                    (report.skipped_cube_bookmarks > 0).then(|| {
                                        I18n::format(
                                            locale,
                                            "database-backup",
                                            "standaloneSkippedCubeBookmarks",
                                            &[(
                                                "count",
                                                Param::from(report.skipped_cube_bookmarks as i64),
                                            )],
                                        )
                                    });
                                div()
                                    .v_flex()
                                    .gap(px(8.0))
                                    .child(
                                        StatusBanner::new(
                                            "backup-standalone-done",
                                            BannerKind::Success,
                                            banner_text,
                                        )
                                        .palette(p),
                                    )
                                    .child(
                                        div()
                                            .id("backup-standalone-counts")
                                            .test_support()
                                            .h_flex()
                                            .gap(px(16.0))
                                            .flex_wrap()
                                            .p(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(p.surface_alt)
                                            .text_table()
                                            .children(counts),
                                    )
                                    .when_some(skipped_cube_msg, |this, msg| {
                                        this.child(div().text_meta().text_color(p.muted).child(msg))
                                    })
                                    .into_any_element()
                            }
                            StandaloneImportPhase::Error { message, .. } => StatusBanner::new(
                                "backup-standalone-error",
                                BannerKind::Error,
                                message.clone(),
                            )
                            .palette(p)
                            .into_any_element(),
                        }),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_backup_diff_produces_positive_negative_and_zero_directions() {
        let contents = BackupContents {
            created_at: None,
            matches: 150,
            saved_positions: 20,
            learning_cards: 40,
        };
        let target = BackupTargetCounts {
            matches: 100,
            saved_positions: 35,
            learning_cards: 40,
        };
        let rows = compute_backup_diff(&contents, &target);
        assert_eq!(rows[0].diff, 50);
        assert_eq!(rows[0].direction, CountDiffDirection::Increase);
        assert_eq!(format_signed_diff(Locale::En, rows[0].diff), "+50");

        assert_eq!(rows[1].diff, -15);
        assert_eq!(rows[1].direction, CountDiffDirection::Decrease);
        assert_eq!(format_signed_diff(Locale::En, rows[1].diff), "-15");

        assert_eq!(rows[2].diff, 0);
        assert_eq!(rows[2].direction, CountDiffDirection::Unchanged);
        assert_eq!(format_signed_diff(Locale::En, rows[2].diff), "0");
    }

    #[test]
    fn parses_valid_backup_filename_timestamps_and_rejects_impossible_dates() {
        let valid = parse_backup_filename_timestamp("neondojo-2026-11-22-140509.neondojo-sqlite");
        assert!(valid.is_some());
        assert_eq!(valid.unwrap().to_rfc3339(), "2026-11-22T14:05:09+00:00");
        let valid_sqlite =
            parse_backup_filename_timestamp("neondojo-2026-11-22-140509.neondojo-sqlite");
        assert_eq!(
            valid_sqlite.unwrap().to_rfc3339(),
            "2026-11-22T14:05:09+00:00"
        );
        assert!(
            parse_backup_filename_timestamp("neondojo-2026-02-30-120000.neondojo-sqlite").is_none()
        );
        assert!(
            parse_backup_filename_timestamp("neondojo-2026-11-22-240000.neondojo-sqlite").is_none()
        );
        assert!(
            parse_backup_filename_timestamp("neondojo-2026-12-07-1é345.neondojo-sqlite").is_none()
        );
        assert!(parse_backup_filename_timestamp("other.neondojo-sqlite").is_none());
    }

    #[gpui_kit::test]
    fn cancelling_restore_keeps_unsaved_notes(cx: &mut gpui_kit::TestAppContext) {
        use crate::local_state::LocalUiState;
        use crate::shell::WorkspaceId;
        use crate::workspaces::analysis::state::NoteTargetKey;
        use gpui_kit::WindowOptions;
        use neondojo::annotations::AnnotationKind;

        let (window, shell) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .unwrap()
        });
        let (dialog, analysis) = cx
            .update_window(window, |_, window, cx| {
                shell.update(cx, |shell, cx| {
                    shell.select_workspace(WorkspaceId::Analysis, window, cx)
                });
                let analysis = shell.read(cx).analysis_workspace().unwrap();
                analysis
                    .read(cx)
                    .notes_drafts
                    .clone()
                    .update(cx, |drafts, _| {
                        drafts
                            .ensure_entry(NoteTargetKey {
                                kind: AnnotationKind::Position,
                                target_id: uuid::Uuid::new_v4(),
                            })
                            .set_comment("Keep this draft".into())
                            .unwrap();
                    });
                let busy = ModalBusyLock::new_entity(false, cx);
                let backup = cx.new(|cx| DatabaseBackupWorkspace::new(Some(shell.downgrade()), cx));
                let dialog = cx.new(|cx| {
                    let mut dialog = RestoreReviewDialog::new(
                        PathBuf::from("unused.neondojo-sqlite"),
                        BackupContents {
                            created_at: None,
                            matches: 0,
                            saved_positions: 0,
                            learning_cards: 0,
                        },
                        busy,
                        backup,
                        cx,
                    );
                    dialog.target_counts = TargetCountsState::Ready(BackupTargetCounts {
                        matches: 0,
                        saved_positions: 0,
                        learning_cards: 0,
                    });
                    dialog
                });
                dialog.update(cx, |dlg, cx| dlg.request_restore(window, cx));
                (dialog, analysis)
            })
            .unwrap();

        cx.run_until_parked();
        let (title, _) = cx
            .pending_prompt()
            .expect("restore asks about unsaved notes");
        assert_eq!(title, "Save your notes before restoring the backup?");
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        cx.read(|cx| {
            assert_eq!(analysis.read(cx).unsaved_note_count(cx), 1);
            let dialog = dialog.read(cx);
            assert!(dialog.can_replace());
            assert!(!dialog.busy.is_busy_cx(cx));
        });
    }

    #[test]
    fn restore_with_no_disk_space_shows_localized_storage_guidance() {
        let error = DomainError::new(
            ErrorKind::Internal,
            neondojo::api::ErrorBody {
                error: "database or disk is full".into(),
                code: Some("restore_storage_full".into()),
                issues: None,
            },
        );
        assert_eq!(
            classify_restore_error(Locale::De, &error),
            RestoreFailureKind::Other(
                "Das Bibliotheksvolume ist voll. Gib Speicherplatz frei und versuche die Wiederherstellung erneut.".into(),
            )
        );
    }

    #[test]
    fn classifies_409_busy_and_503_drain_restore_errors_distinctly() {
        let busy = DomainError::conflict("Database backup or restore is already in progress");
        assert!(matches!(
            classify_restore_error(Locale::En, &busy),
            RestoreFailureKind::BusyConflict(_)
        ));
        let drain = DomainError::restore_in_progress();
        assert!(matches!(
            classify_restore_error(Locale::En, &drain),
            RestoreFailureKind::DrainUnavailable(_)
        ));
    }

    #[test]
    fn formats_standalone_import_counts_in_english_and_german() {
        let report = StandaloneImportReport {
            matches_imported: 2,
            matches_skipped: 1,
            retained_hosts_imported: 1,
            retained_hosts_skipped: 0,
            match_details_applied: 2,
            notes_imported: 3,
            notes_skipped: 0,
            saved_positions_imported: 4,
            saved_positions_skipped: 2,
            skipped_cube_bookmarks: 1,
            practice_attempts_imported: 5,
            practice_attempts_skipped: 0,
        };
        assert!(report.imported_any());

        let en = format_standalone_import_counts(Locale::En, &report);
        assert_eq!(
            en,
            vec![
                "Matches: 2 (1 already present)",
                "Saved-position hosts: 1",
                "Notes: 3",
                "Saved positions: 4 (2 already present)",
                "Practice attempts: 5",
            ]
        );

        let de = format_standalone_import_counts(Locale::De, &report);
        assert_eq!(
            de,
            vec![
                "Matches: 2 (1 bereits vorhanden)",
                "Positionshosts: 1",
                "Notizen: 3",
                "Gespeicherte Positionen: 4 (2 bereits vorhanden)",
                "Übungsversuche: 5",
            ]
        );

        let empty = StandaloneImportReport {
            matches_skipped: 2,
            ..StandaloneImportReport::default()
        };
        assert!(!empty.imported_any());
        // Retained-host line is omitted when both imported and skipped are 0.
        assert_eq!(format_standalone_import_counts(Locale::En, &empty).len(), 4);
    }

    #[test]
    fn restore_instructions_match_the_active_store_in_both_languages() {
        for locale in [Locale::En, Locale::De] {
            let guidance = restore_guidance(locale);
            assert!(guidance.contains(".neondojo-sqlite"));
            assert!(guidance.contains("Standalone"));
        }
    }

    #[gpui_kit::test]
    async fn main_backup_panel_switches_to_the_previous_library(cx: &mut gpui_kit::TestAppContext) {
        use crate::{
            app_context::{DesktopAppContext, shutdown_core_runtime},
            configure_app,
            local_state::LocalUiState,
            tokio_bridge::TokioBridge,
        };
        use gpui_kit::{WindowOptions, test::TestWindowExt};
        use neondojo::{
            facade::BackendFacade,
            runtime::{CoreConfig, CoreRuntime},
        };
        use std::{
            sync::Arc,
            time::{Duration, Instant},
        };

        let folder = tempfile::tempdir().unwrap();
        let library = folder.path().join("main.sqlite3");
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../backend/tests/fixtures/analysis-game1.sgf");
        let handle = cx.update(|cx| {
            cx.background_executor().allow_parking();
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            TokioBridge::init(cx).unwrap();
            TokioBridge::handle(cx)
        });
        let (runtime, facade) = handle.block_on(async {
            let runtime = Arc::new(
                CoreRuntime::start(CoreConfig::on_library(library.clone()))
                    .await
                    .unwrap(),
            );
            let facade = BackendFacade::new(runtime.state().clone());
            let snapshot = facade.export_backup_to_path(folder.path()).await.unwrap();
            facade.import_match_path(&fixture, None).await.unwrap();
            facade.restore_backup_path(&snapshot, true).await.unwrap();
            assert_eq!(facade.backup_target_counts().await.unwrap().matches, 0);
            (runtime, facade)
        });
        let (window, _) = cx.update(|cx| {
            let mut context = cx.global::<DesktopAppContext>().clone();
            context.bootstrap.library = Some(library.clone());
            context.set_connected(runtime.clone(), facade.clone());
            cx.set_global(context);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|cx| {
                    let mut workspace = DatabaseBackupWorkspace::new(None, cx);
                    workspace.set_visible(true, cx);
                    workspace
                })
            })
            .unwrap()
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            let clicked = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    if window
                        .try_find("backup-switch-previous")
                        .is_some_and(|button| button.visible())
                    {
                        window.click("backup-switch-previous", cx);
                        true
                    } else {
                        false
                    }
                })
                .unwrap();
            if clicked {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the previous library was never offered"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let (title, _) = cx.pending_prompt().expect("switch needs confirmation");
        assert_eq!(title, "Switch to Previous Library?");
        cx.simulate_prompt_answer("Switch to Previous Library");

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            let restored = handle.block_on(async {
                facade
                    .backup_target_counts()
                    .await
                    .is_ok_and(|counts| counts.matches == 1)
            });
            if restored {
                break;
            }
            assert!(Instant::now() < deadline, "previous library did not open");
            std::thread::sleep(Duration::from_millis(10));
        }
        handle.block_on(shutdown_core_runtime(runtime));
    }

    #[gpui_kit::test]
    async fn standalone_import_panel_renders_on_sqlite_library_and_imports_standalone_file(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::{
            app_context::{DesktopAppContext, shutdown_core_runtime},
            configure_app,
            local_state::LocalUiState,
            tokio_bridge::TokioBridge,
        };
        use gpui_kit::{WindowOptions, prelude::*, test::TestWindowExt};
        use neondojo::{
            decision_library::DecisionLibrary,
            facade::BackendFacade,
            runtime::{CoreConfig, CoreRuntime},
        };
        use std::{
            path::Path,
            sync::{
                Arc,
                atomic::{AtomicUsize, Ordering},
            },
            time::{Duration, Instant},
        };

        let tmp = tempfile::tempdir().expect("tempdir");
        let main_lib = tmp.path().join("main.sqlite3");
        let standalone_lib = tmp.path().join("standalone.sqlite3");
        let missing_lib = tmp.path().join("missing.sqlite3");
        let wc2014 =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../backend/tests/fixtures/WC2014.xg");

        cx.update(|cx| {
            cx.background_executor().allow_parking();
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            TokioBridge::init(cx).expect("init tokio bridge");
        });

        let imported_events = Arc::new(AtomicUsize::new(0));
        let imported_events_sub = Arc::clone(&imported_events);
        let (window, workspace) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, move |_, cx| {
                    let ws = cx.new(|cx| DatabaseBackupWorkspace::new(None, cx));
                    cx.subscribe(&ws, move |_, event: &DatabaseBackupEvent, _| {
                        if matches!(event, DatabaseBackupEvent::StandaloneImported) {
                            imported_events_sub.fetch_add(1, Ordering::SeqCst);
                        }
                    })
                    .detach();
                    ws
                })
            })
            .expect("open backup window");

        // Import becomes available once the target library has opened.
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("backup-standalone-import-panel").is_none());
        })
        .expect("render before opening library");

        // Build a real Standalone library and boot the main app runtime on a SQLite library.
        let handle = cx.update(|cx| TokioBridge::handle(cx));
        let (runtime, facade) = handle.block_on(async {
            let standalone = DecisionLibrary::sqlite(standalone_lib.clone())
                .await
                .expect("open standalone library");
            let checker = standalone.import(wc2014).await.expect("import WC2014");
            standalone
                .save(&checker, "Imported from Standalone UI".into())
                .await
                .expect("save note");
            standalone
                .set_saved(&checker, true)
                .await
                .expect("save position");
            drop(standalone);

            let runtime = Arc::new(
                CoreRuntime::start(CoreConfig::on_library(main_lib.clone()))
                    .await
                    .expect("start main sqlite runtime"),
            );
            let facade = BackendFacade::new(runtime.state().clone());
            (runtime, facade)
        });

        cx.update(|cx| {
            let mut app_ctx = cx.global::<DesktopAppContext>().clone();
            app_ctx.bootstrap.library = Some(main_lib.clone());
            app_ctx.set_connected(Arc::clone(&runtime), facade);
            cx.set_global(app_ctx);
        });

        // Now the Standalone import panel is visible.
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("backup-standalone-import-panel").visible());
            workspace.update(cx, |ws, cx| {
                ws.import_standalone_path(standalone_lib.clone(), cx);
            });
        })
        .expect("start first standalone import");

        let wait_until_idle = |cx: &mut gpui_kit::TestAppContext| {
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                cx.run_until_parked();
                let pending = cx.read_entity(&workspace, |ws, _| {
                    matches!(
                        ws.standalone_import_phase,
                        StandaloneImportPhase::Pending(_)
                    )
                });
                if !pending {
                    break;
                }
                assert!(Instant::now() < deadline, "standalone import timed out");
                std::thread::sleep(Duration::from_millis(20));
            }
        };

        wait_until_idle(cx);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("backup-standalone-done").visible());
            assert!(window.find("backup-standalone-counts").visible());
        })
        .expect("render first standalone result");
        cx.read_entity(&workspace, |ws, _| match &ws.standalone_import_phase {
            StandaloneImportPhase::Done { report, .. } => {
                assert_eq!(report.matches_imported, 1);
                assert_eq!(report.notes_imported, 1);
                assert_eq!(report.saved_positions_imported, 1);
            }
            other => panic!("expected Done phase, got {other:?}"),
        });
        assert_eq!(imported_events.load(Ordering::SeqCst), 1);

        // Second import of the same file is idempotent and does not emit StandaloneImported again.
        cx.update_window(window, |_, _, cx| {
            workspace.update(cx, |ws, cx| {
                ws.import_standalone_path(standalone_lib.clone(), cx);
            });
        })
        .expect("start repeat standalone import");
        wait_until_idle(cx);
        cx.read_entity(&workspace, |ws, _| match &ws.standalone_import_phase {
            StandaloneImportPhase::Done { report, .. } => {
                assert!(!report.imported_any());
                assert_eq!(report.matches_skipped, 1);
            }
            other => panic!("expected Done phase on repeat, got {other:?}"),
        });
        assert_eq!(imported_events.load(Ordering::SeqCst), 1);

        // Missing file renders the error banner.
        cx.update_window(window, |_, _, cx| {
            workspace.update(cx, |ws, cx| {
                ws.import_standalone_path(missing_lib, cx);
            });
        })
        .expect("start missing file standalone import");
        wait_until_idle(cx);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("backup-standalone-error").visible());
        })
        .expect("render standalone error");

        let prior = cx.update(|cx| {
            let mut app_ctx = cx.global::<DesktopAppContext>().clone();
            let prior = app_ctx.take_runtime_for_shutdown();
            cx.set_global(app_ctx);
            prior
        });
        drop(runtime);
        if let Some(prior) = prior {
            handle.block_on(shutdown_core_runtime(prior));
        }
    }
}
