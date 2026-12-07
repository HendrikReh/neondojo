//! The Library File sheet: create a main SQLite library, open one, transfer
//! the PostgreSQL library into a new one, or go back to PostgreSQL.
//!
//! Every choice saves `library_path` in `bootstrap.json` and restarts the
//! backend on the chosen store. Until the cutover the sheet is reached from
//! the File menu; launch behaviour is unchanged.

use crate::app_context::{DesktopAppContext, library_error_message, shutdown_core_runtime};
use crate::i18n::{UiText, current_locale};
use crate::local_state::LocalUiState;
use crate::shell::{AppNotice, AppShell};
use crate::theme::{NeonTheme, NeonTypographyExt};
use crate::tokio_bridge::TokioBridge;
use crate::ui::action_button::ActionButton;
use crate::ui::banners::BannerKind;
use crate::ui::modal::{ModalBusyLock, ModalConfig, ModalSize, open_modal_dialog};
use anyhow::Context as _;
use gpui_kit::{
    App, AppContext, BorrowAppContext, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, PathPromptOptions, Styled, TestSupportExt, Window, base::StyledExt,
    component::WindowExt, div, prelude::FluentBuilder, px,
};
use neondojo::library::transfer::{
    CancellationToken, TransferError, TransferProgress, TransferReport, transfer_with,
};
use neondojo::library::{Library, OpenError};
use neondojo_i18n::{I18n, Locale, Param};
use sqlx::postgres::PgPoolOptions;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;

/// Default file name offered for a new library.
pub const DEFAULT_FILE_NAME: &str = "library.sqlite3";

/// Create a library at `path`. A file already there is refused, so a
/// library is never replaced.
pub async fn create_library(path: PathBuf) -> anyhow::Result<()> {
    neondojo::sqlite_store::ensure_supported_sqlite()?;
    Library::create_new(path).await?.close().await
}

/// Open the library at `path` and close it again: the app switches only to a
/// file this build can open.
pub async fn check_library(path: PathBuf) -> anyhow::Result<()> {
    neondojo::sqlite_store::ensure_supported_sqlite()?;
    Library::open_existing(path).await?.close().await
}

/// Copy the PostgreSQL library at `database_url` into a new library at
/// `destination`.
pub async fn transfer_postgres(
    database_url: &str,
    destination: &Path,
    progress: impl Fn(&TransferProgress) + Send + 'static,
    cancel: CancellationToken,
) -> anyhow::Result<TransferReport> {
    neondojo::sqlite_store::ensure_supported_sqlite()?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(10))
        .connect(database_url)
        .await
        .context("Could not connect to PostgreSQL")?;
    let report = transfer_with(&pool, destination, progress, cancel).await;
    pool.close().await;
    report
}

/// Explain a failed choice in the user's language. Errors the sheet does not
/// know keep their English text.
pub fn error_message(locale: Locale, error: &anyhow::Error) -> String {
    if let Some(error) = error.downcast_ref::<OpenError>() {
        return library_error_message(locale, error);
    }
    let Some(error) = error.downcast_ref::<TransferError>() else {
        return format!("{error:#}");
    };
    let t = |key| I18n::t(locale, "library-file", key).to_owned();
    match error {
        TransferError::Cancelled => t("cancelled"),
        TransferError::DestinationExists { path } => I18n::format(
            locale,
            "library-file",
            "exists",
            &[("path", Param::from(path.display().to_string()))],
        ),
        TransferError::UnfinishedMigration => t("unfinishedMigration"),
        TransferError::OtherMigration { found, expected } => I18n::format(
            locale,
            "library-file",
            "otherMigration",
            &[
                ("found", Param::from(*found)),
                ("expected", Param::from(*expected)),
            ],
        ),
        TransferError::SchemaDiffers { differences } => I18n::format(
            locale,
            "library-file",
            "schemaDiffers",
            &[("differences", Param::from(differences.join("; ")))],
        ),
    }
}

/// What the sheet is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    /// Creating or checking a library file.
    Opening,
    /// Stopping the backend and connecting to PostgreSQL.
    Connecting,
    Copied {
        done: usize,
        total: usize,
    },
    Verifying,
    Failed(String),
}

impl Phase {
    pub fn is_working(&self) -> bool {
        !matches!(self, Self::Idle | Self::Failed(_))
    }

    /// The line the sheet shows for this phase.
    pub fn status(&self, locale: Locale) -> Option<String> {
        let t = |key| I18n::t(locale, "library-file", key).to_owned();
        match self {
            Self::Idle => None,
            Self::Opening => Some(t("opening")),
            Self::Connecting => Some(t("connecting")),
            Self::Copied { done, total } => Some(I18n::format(
                locale,
                "library-file",
                "copied",
                &[("done", Param::from(*done)), ("total", Param::from(*total))],
            )),
            Self::Verifying => Some(t("verifying")),
            Self::Failed(message) => Some(message.clone()),
        }
    }
}

impl From<&TransferProgress> for Phase {
    fn from(progress: &TransferProgress) -> Self {
        match progress {
            TransferProgress::Copied { done, total, .. } => Self::Copied {
                done: *done,
                total: *total,
            },
            TransferProgress::Verifying => Self::Verifying,
        }
    }
}

/// State behind the open sheet.
pub struct LibraryFileSheet {
    pub phase: Phase,
    cancel: Option<CancellationToken>,
    busy: ModalBusyLock,
}

impl LibraryFileSheet {
    fn set_phase(&mut self, phase: Phase, cx: &mut Context<Self>) {
        self.busy.set_busy_cx(phase.is_working(), cx);
        if !phase.is_working() {
            self.cancel = None;
        }
        self.phase = phase;
        cx.notify();
    }
}

#[derive(Clone, Copy)]
enum Choice {
    Create,
    Open,
}

fn current_library(cx: &App) -> Option<PathBuf> {
    cx.try_global::<DesktopAppContext>()
        .and_then(|ctx| ctx.bootstrap.library.clone())
}

impl AppShell {
    /// Open the Library File sheet.
    pub fn open_library_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let busy = ModalBusyLock::new_entity(false, cx);
        let sheet = cx.new(|_| LibraryFileSheet {
            phase: Phase::Idle,
            cancel: None,
            busy: busy.clone(),
        });
        let shell = cx.entity();
        let config = ModalConfig::new(UiText::localized("library-file", "sheetTitle"))
            .size(ModalSize::Standard)
            .busy_lock(busy);
        let body_sheet = sheet.clone();
        let footer_sheet = sheet;

        open_modal_dialog(
            window,
            cx,
            config,
            move |_: &mut Window, cx: &mut App| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let current = match current_library(cx) {
                    Some(path) => I18n::format(
                        locale,
                        "library-file",
                        "currentLibrary",
                        &[("path", Param::from(path.display().to_string()))],
                    ),
                    None => I18n::t(locale, "library-file", "currentPostgres").to_owned(),
                };
                let phase = body_sheet.read(cx).phase.clone();
                let failed = matches!(phase, Phase::Failed(_));
                div()
                    .id("library-file-body")
                    .test_support()
                    .v_flex()
                    .gap(px(10.0))
                    .child(div().text_body().child(current))
                    .child(div().text_body().text_color(p.muted).child(I18n::t(
                        locale,
                        "library-file",
                        "help",
                    )))
                    .when_some(phase.status(locale), |el, status| {
                        el.child(
                            div()
                                .id("library-file-status")
                                .text_body()
                                .when(failed, |el| el.text_color(p.danger_text))
                                .child(status),
                        )
                    })
                    .into_any_element()
            },
            Some(move |_: &mut Window, cx: &mut App| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let t = |key| I18n::t(locale, "library-file", key);
                let state = footer_sheet.read(cx);
                let repaint = footer_sheet.clone();
                let row = div().h_flex().gap(px(8.0));
                if state.phase.is_working() {
                    let cancel = state.cancel.clone();
                    return row
                        .child(
                            ActionButton::new("library-file-cancel")
                                .label(I18n::t(locale, "profile", "cancel"))
                                .disabled(cancel.as_ref().is_none_or(|c| c.is_cancelled()))
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    if let Some(cancel) = &cancel {
                                        cancel.cancel();
                                    }
                                    repaint.update(cx, |_, cx| cx.notify());
                                }),
                        )
                        .into_any_element();
                }
                let on_library = current_library(cx).is_some();
                // A start in flight would race the switch.
                let connecting = cx
                    .try_global::<DesktopAppContext>()
                    .is_some_and(|ctx| ctx.connection.is_connecting());
                let (s1, s2, s3, s4) = (shell.clone(), shell.clone(), shell.clone(), shell.clone());
                let pg_sheet = footer_sheet.clone();
                let (k1, k2, k3) = (
                    footer_sheet.clone(),
                    footer_sheet.clone(),
                    footer_sheet.clone(),
                );
                row.when(on_library, |row| {
                    row.child(
                        ActionButton::new("library-file-postgres")
                            .disabled(connecting)
                            .label(t("usePostgres"))
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                s1.update(cx, |shell, cx| {
                                    if let Err(err) = shell.switch_library(None, window, cx) {
                                        pg_sheet.update(cx, |s, cx| {
                                            s.set_phase(
                                                Phase::Failed(error_message(locale, &err)),
                                                cx,
                                            )
                                        });
                                    } else {
                                        window.close_dialog(cx);
                                    }
                                });
                            }),
                    )
                })
                .child(
                    ActionButton::new("library-file-open")
                        .disabled(connecting)
                        .label(t("openLibrary"))
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            let sheet = k1.clone();
                            s2.update(cx, |shell, cx| {
                                shell.choose_library(Choice::Open, sheet, window, cx)
                            });
                        }),
                )
                .child(
                    ActionButton::new("library-file-new")
                        .disabled(connecting)
                        .label(t("newLibrary"))
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            let sheet = k2.clone();
                            s3.update(cx, |shell, cx| {
                                shell.choose_library(Choice::Create, sheet, window, cx)
                            });
                        }),
                )
                .child(
                    ActionButton::new("library-file-transfer")
                        .disabled(connecting)
                        .label(t("transfer"))
                        .primary()
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            let sheet = k3.clone();
                            s4.update(cx, |shell, cx| shell.transfer_library(sheet, window, cx));
                        }),
                )
                .into_any_element()
            }),
            None,
        );
    }

    /// Save `library` (or PostgreSQL for `None`) as the store and restart the
    /// backend on it. The workspaces start over, as after a restore.
    pub fn switch_library(
        &mut self,
        library: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        cx.update_global::<DesktopAppContext, _>(|ctx, _| ctx.update_library_path(library))
            .context("Could not save bootstrap.json")?;
        self.boot_backend_async(window, cx);
        self.trigger_app_reset("library_switch", window, cx);
        Ok(())
    }

    fn choose_library(
        &mut self,
        choice: Choice,
        sheet: Entity<LibraryFileSheet>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = current_locale(cx);
        let prompt: Pin<Box<dyn Future<Output = Option<PathBuf>>>> = match choice {
            Choice::Create => {
                let path = cx
                    .prompt_for_new_path(&LocalUiState::app_support_dir(), Some(DEFAULT_FILE_NAME));
                Box::pin(async move { path.await.ok().and_then(Result::ok).flatten() })
            }
            Choice::Open => {
                let paths = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(I18n::t(locale, "library-file", "openLibrary").into()),
                });
                Box::pin(async move {
                    let paths = paths.await.ok().and_then(Result::ok).flatten()?;
                    paths.into_iter().next()
                })
            }
        };
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = prompt.await else {
                return;
            };
            let current = cx.update(|_, cx| current_library(cx)).ok().flatten();
            if current.as_ref() == Some(&path) {
                let _ = cx.update(|window, cx| window.close_dialog(cx));
                return;
            }
            sheet.update(cx, |s, cx| s.set_phase(Phase::Opening, cx));
            let target = path.clone();
            let Ok(task) = cx.update(|_, cx| {
                TokioBridge::spawn_write(cx, async move {
                    match choice {
                        Choice::Create => create_library(target).await,
                        Choice::Open => check_library(target).await,
                    }
                })
            }) else {
                return;
            };
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |shell, window, cx| {
                match result.and_then(|()| shell.switch_library(Some(path), window, cx)) {
                    Ok(()) => {
                        sheet.update(cx, |s, cx| s.set_phase(Phase::Idle, cx));
                        window.close_dialog(cx);
                    }
                    Err(err) => sheet.update(cx, |s, cx| {
                        s.set_phase(Phase::Failed(error_message(locale, &err)), cx)
                    }),
                }
            });
        })
        .detach();
    }

    /// Stop the backend, copy the PostgreSQL library into a new file and
    /// switch to it. A failed or cancelled transfer starts the previous store
    /// again and leaves no file.
    fn transfer_library(
        &mut self,
        sheet: Entity<LibraryFileSheet>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = current_locale(cx);
        let prompt =
            cx.prompt_for_new_path(&LocalUiState::app_support_dir(), Some(DEFAULT_FILE_NAME));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(destination))) = prompt.await else {
                return;
            };
            let cancel = CancellationToken::new();
            let (sender, mut progress) = tokio::sync::mpsc::unbounded_channel();
            let started = this.update_in(cx, |_, _, cx| {
                sheet.update(cx, |s, cx| {
                    s.set_phase(Phase::Connecting, cx);
                    s.cancel = Some(cancel.clone());
                });
                let (prior, database_url) = cx.update_global::<DesktopAppContext, _>(|ctx, _| {
                    (
                        ctx.take_runtime_for_connecting(),
                        ctx.bootstrap.database_url.clone(),
                    )
                });
                let destination = destination.clone();
                TokioBridge::spawn_write(cx, async move {
                    if let Some(prior) = prior {
                        shutdown_core_runtime(prior).await;
                    }
                    let report = move |step: &TransferProgress| {
                        let _ = sender.send(Phase::from(step));
                    };
                    transfer_postgres(&database_url, &destination, report, cancel).await
                })
            });
            let Ok(task) = started else {
                return;
            };
            while let Some(phase) = progress.recv().await {
                sheet.update(cx, |s, cx| {
                    s.phase = phase;
                    cx.notify();
                });
            }
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |shell, window, cx| {
                match result
                    .and_then(|_| shell.switch_library(Some(destination.clone()), window, cx))
                {
                    Ok(()) => {
                        sheet.update(cx, |s, cx| s.set_phase(Phase::Idle, cx));
                        window.close_dialog(cx);
                        shell.push_notice(
                            AppNotice {
                                id: "library-transferred".into(),
                                kind: BannerKind::Success,
                                title: Some(UiText::localized("library-file", "sheetTitle")),
                                message: UiText::formatted(
                                    "library-file",
                                    "transferred",
                                    [("path", Param::from(destination.display().to_string()))],
                                ),
                                dismissible: true,
                            },
                            cx,
                        );
                    }
                    Err(err) => {
                        sheet.update(cx, |s, cx| {
                            s.set_phase(Phase::Failed(error_message(locale, &err)), cx)
                        });
                        shell.boot_backend_async(window, cx);
                    }
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn failed_bootstrap_save_keeps_the_current_library_and_workspace(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("A.sqlite3");
        let (window, shell) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            cx.update_global::<DesktopAppContext, _>(|ctx, _| {
                ctx.bootstrap.library = Some(old.clone());
                let blocked = dir.path().join("regular-file");
                std::fs::write(&blocked, []).unwrap();
                ctx.bootstrap.bootstrap_file = blocked.join("bootstrap.json");
            });
            gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |shell, cx| {
                let before = shell.reset_generation();
                let err = shell
                    .switch_library(Some(dir.path().join("B.sqlite3")), window, cx)
                    .unwrap_err();
                assert!(err.to_string().contains("bootstrap.json"));
                assert_eq!(current_library(cx).as_ref(), Some(&old));
                assert_eq!(shell.reset_generation(), before);
                assert!(
                    shell
                        .notices()
                        .iter()
                        .all(|n| n.id != "library-transferred")
                );
            })
        })
        .unwrap();
    }

    #[tokio::test]
    async fn a_new_library_never_replaces_a_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(DEFAULT_FILE_NAME);
        Library::create_new(path.clone())
            .await
            .unwrap()
            .close()
            .await
            .unwrap();
        Library::open_existing(path.clone())
            .await
            .unwrap()
            .close()
            .await
            .unwrap();

        let error = Library::create_new(path.clone()).await.err().unwrap();
        assert_eq!(
            error.downcast_ref::<TransferError>(),
            Some(&TransferError::DestinationExists { path: path.clone() })
        );
        assert_eq!(
            error_message(Locale::De, &error),
            format!(
                "{} gibt es bereits. Wähle einen neuen Dateinamen.",
                path.display()
            )
        );
    }

    #[tokio::test]
    async fn a_file_that_is_no_library_is_explained_before_switching() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notes.txt");
        std::fs::write(&path, "not a library").unwrap();
        let error = Library::open_existing(path).await.err().unwrap();
        assert_eq!(
            error_message(Locale::En, &error),
            "This file is not a NeonDojo library."
        );
    }

    #[tokio::test]
    async fn open_never_initializes_an_empty_or_missing_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(DEFAULT_FILE_NAME);
        assert!(Library::open_existing(path.clone()).await.is_err());
        assert!(!path.exists());
        std::fs::write(&path, []).unwrap();
        let error = Library::open_existing(path.clone()).await.err().unwrap();
        assert_eq!(
            error.downcast_ref::<OpenError>(),
            Some(&OpenError::NotALibrary)
        );
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
    }

    #[tokio::test]
    async fn file_choices_check_the_linked_sqlite_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(DEFAULT_FILE_NAME);
        let create = create_library(path.clone()).await;
        assert_eq!(
            create.is_ok(),
            neondojo::sqlite_store::ensure_supported_sqlite().is_ok()
        );
        assert_eq!(path.exists(), create.is_ok());
        if create.is_err() {
            Library::create_new(path.clone())
                .await
                .unwrap()
                .close()
                .await
                .unwrap();
            let error = check_library(path).await.unwrap_err();
            assert!(error.to_string().contains("requires SQLite"));
        } else {
            check_library(path).await.unwrap();
        }
    }

    #[tokio::test]
    async fn an_unreachable_postgres_fails_without_a_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(DEFAULT_FILE_NAME);
        let error = transfer_postgres(
            "postgres://nobody:nothing@127.0.0.1:1/none",
            &path,
            |_| {},
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
        let expected = if neondojo::sqlite_store::ensure_supported_sqlite().is_ok() {
            "Could not connect to PostgreSQL"
        } else {
            "NeonDojo requires SQLite"
        };
        assert!(format!("{error:#}").starts_with(expected));
        assert!(!path.exists());
    }

    #[test]
    fn transfer_refusals_read_in_each_language() {
        let cases = [
            (
                TransferError::Cancelled,
                "The transfer was cancelled.",
                "Die Übertragung wurde abgebrochen.",
            ),
            (
                TransferError::UnfinishedMigration,
                "The PostgreSQL library has an unfinished migration. Repair it before the transfer.",
                "Die PostgreSQL-Bibliothek hat eine unvollständige Migration. Repariere sie vor der Übertragung.",
            ),
            (
                TransferError::OtherMigration {
                    found: 114,
                    expected: 118,
                },
                "The PostgreSQL library is at migration 114, and this build transfers migration 118. Open the library once with the matching NeonDojo build first.",
                "Die PostgreSQL-Bibliothek ist auf Migration 114, und dieser Build überträgt Migration 118. Öffne die Bibliothek zuerst einmal mit dem passenden NeonDojo-Build.",
            ),
            (
                TransferError::SchemaDiffers {
                    differences: vec!["matches.note".into(), "jobs".into()],
                },
                "The SQLite schema of this build does not match the PostgreSQL schema (matches.note; jobs).",
                "Das SQLite-Schema dieses Builds passt nicht zum PostgreSQL-Schema (matches.note; jobs).",
            ),
        ];
        for (error, english, german) in cases {
            let error = anyhow::Error::from(error);
            assert_eq!(error_message(Locale::En, &error), english);
            assert_eq!(error_message(Locale::De, &error), german);
        }
    }

    #[test]
    fn progress_reads_in_each_language() {
        let copied = Phase::Copied { done: 3, total: 40 };
        assert_eq!(copied.status(Locale::En).unwrap(), "Copied 3 of 40 tables…");
        assert_eq!(
            copied.status(Locale::De).unwrap(),
            "3 von 40 Tabellen kopiert …"
        );
        assert_eq!(
            Phase::Verifying.status(Locale::De).unwrap(),
            "Die Bibliothek wird geprüft …"
        );
        assert!(Phase::Verifying.is_working());
        assert!(!Phase::Failed("x".into()).is_working());
        assert_eq!(Phase::Idle.status(Locale::En), None);
    }
}
