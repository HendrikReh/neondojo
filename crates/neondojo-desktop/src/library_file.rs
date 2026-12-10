//! Create or open a SQLite library.

use crate::app_context::{DesktopAppContext, library_error_message};
use crate::i18n::{UiText, current_locale};
use crate::local_state::LocalUiState;
use crate::shell::{AppShell, LibraryChange};
use crate::theme::{NeonTheme, NeonTypographyExt};
use crate::tokio_bridge::TokioBridge;
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{ModalBusyLock, ModalConfig, ModalSize, dialog_card, open_modal_dialog};
use anyhow::Context as _;
use gpui_kit::{
    App, AppContext, BorrowAppContext, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, PathPromptOptions, Styled, TestSupportExt, Window, base::StyledExt,
    component::WindowExt, div, prelude::FluentBuilder, px,
};
use neondojo::library::{Library, OpenError};
use neondojo_i18n::{I18n, Locale, Param};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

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

/// Explain a failed choice in the user's language. Errors the sheet does not
/// know keep their English text.
pub fn error_message(locale: Locale, error: &anyhow::Error) -> String {
    if let Some(error) = error.downcast_ref::<OpenError>() {
        return library_error_message(locale, error);
    }
    crate::diagnostics::redact_uri_passwords(&format!("{error:#}"))
}

/// What the sheet is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    /// Creating or checking a library file.
    Opening,
    Failed(String),
}

impl Phase {
    pub fn is_working(&self) -> bool {
        matches!(self, Self::Opening)
    }

    /// The line the sheet shows for this phase.
    pub fn status(&self, locale: Locale) -> Option<String> {
        match self {
            Self::Idle => None,
            Self::Opening => Some(I18n::t(locale, "library-file", "opening").to_owned()),
            Self::Failed(message) => Some(message.clone()),
        }
    }
}

/// State behind the open sheet.
pub struct LibraryFileSheet {
    pub phase: Phase,
    busy: ModalBusyLock,
}

impl LibraryFileSheet {
    fn set_phase(&mut self, phase: Phase, cx: &mut Context<Self>) {
        self.busy.set_busy_cx(phase.is_working(), cx);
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
        if self.is_awaiting_startup_profile()
            || self.request_close_dirty_settings(window, cx)
            || window.has_active_dialog(cx)
        {
            return;
        }
        let busy = ModalBusyLock::new_entity(false, cx);
        let sheet = cx.new(|_| LibraryFileSheet {
            phase: Phase::Idle,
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
                    None => I18n::t(locale, "library-file", "chooseFirstLibrary").to_owned(),
                };
                let phase = body_sheet.read(cx).phase.clone();
                let failed = matches!(phase, Phase::Failed(_));
                let problem = cx
                    .try_global::<DesktopAppContext>()
                    .and_then(|context| context.bootstrap.problem_message(locale));
                div()
                    .id("library-file-body")
                    .test_support()
                    .v_flex()
                    .gap(px(12.0))
                    .child(
                        dialog_card(p).child(
                            div()
                                .text_body()
                                .when(current_library(cx).is_some(), |el| {
                                    el.mono_font().text_meta()
                                })
                                .text_color(p.text)
                                .child(current),
                        ),
                    )
                    .when_some(problem, |this, problem| {
                        this.child(
                            StatusBanner::new(
                                "library-file-bootstrap-error",
                                BannerKind::Error,
                                problem,
                            )
                            .palette(p),
                        )
                    })
                    .child(div().text_body().text_color(p.muted).child(I18n::t(
                        locale,
                        "library-file",
                        "help",
                    )))
                    .when_some(phase.status(locale), |el, status| {
                        el.child(
                            StatusBanner::new(
                                "library-file-status",
                                if failed {
                                    BannerKind::Error
                                } else {
                                    BannerKind::Info
                                },
                                status,
                            )
                            .palette(p),
                        )
                    })
                    .into_any_element()
            },
            Some(move |_: &mut Window, cx: &mut App| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let t = |key| I18n::t(locale, "library-file", key);
                // Opening a file or starting the backend must finish before switching again.
                let busy = footer_sheet.read(cx).phase.is_working()
                    || cx
                        .try_global::<DesktopAppContext>()
                        .is_some_and(|ctx| ctx.connection.is_connecting());
                let open_shell = shell.clone();
                let new_shell = shell.clone();
                let open_sheet = footer_sheet.clone();
                let new_sheet = footer_sheet.clone();
                let row = div().h_flex().flex_wrap().items_center().gap(px(8.0));
                row.child(
                    ActionButton::new("library-file-new")
                        .icon(ActionIconName::Add)
                        .disabled(busy)
                        .label(t("newLibrary"))
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            let sheet = new_sheet.clone();
                            new_shell.update(cx, |shell, cx| {
                                shell.choose_library(Choice::Create, sheet, window, cx)
                            });
                        }),
                )
                .child(
                    ActionButton::new("library-file-open")
                        .icon(ActionIconName::Open)
                        .primary()
                        .disabled(busy)
                        .label(t("openLibrary"))
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            let sheet = open_sheet.clone();
                            open_shell.update(cx, |shell, cx| {
                                shell.choose_library(Choice::Open, sheet, window, cx)
                            });
                        }),
                )
                .into_any_element()
            }),
            None,
        );
    }

    /// Save the selected library and restart the
    /// backend on it. The workspaces start over, as after a restore.
    pub fn switch_library(
        &mut self,
        library: PathBuf,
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
        if !cx.update_global::<DesktopAppContext, _>(|context, _| context.can_select_library()) {
            cx.notify();
            return;
        }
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
            if current.as_ref() == Some(&path)
                && cx
                    .update(|_, cx| cx.global::<DesktopAppContext>().connection.is_connected())
                    .unwrap_or(false)
            {
                let _ = cx.update(|window, cx| window.close_dialog(cx));
                return;
            }
            sheet.update(cx, |s, cx| s.set_phase(Phase::Opening, cx));
            let Ok(allowed) = this.update_in(cx, |shell, window, cx| {
                shell.confirm_library_change(LibraryChange::Switch, window, cx)
            }) else {
                return;
            };
            if !allowed.await {
                sheet.update(cx, |s, cx| s.set_phase(Phase::Idle, cx));
                return;
            }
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
                match result.and_then(|()| shell.switch_library(path, window, cx)) {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn launch_with_no_saved_path_offers_to_open_or_create_a_library(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::app_context::{BootstrapConfig, resolve_bootstrap_from_path};
        use gpui_kit::test::TestWindowExt;
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("bootstrap.json");
        BootstrapConfig::default()
            .save_atomic(&config_path)
            .unwrap();
        let window = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            cx.set_global(DesktopAppContext::new(resolve_bootstrap_from_path(
                &config_path,
                &[],
            )));
            crate::open_main_window(dir.path().join("ui-state.json"), cx);
            cx.windows()[0]
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("library-file-new").visible());
            assert!(window.find("library-file-open").visible());
            assert!(matches!(
                cx.global::<DesktopAppContext>().connection,
                crate::app_context::BackendConnectionState::Idle
            ));
        })
        .unwrap();
        assert!(!dir.path().join(DEFAULT_FILE_NAME).exists());
    }

    #[gpui_kit::test]
    fn malformed_bootstrap_is_explained_in_the_library_file_sheet(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::app_context::resolve_bootstrap_from_path;
        use gpui_kit::test::TestWindowExt;

        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("bootstrap.json");
        std::fs::write(&config_path, br#"{"library_path":}"#).unwrap();
        let window = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            cx.set_global(DesktopAppContext::new(resolve_bootstrap_from_path(
                &config_path,
                &[],
            )));
            crate::open_main_window(dir.path().join("ui-state.json"), cx);
            cx.windows()[0]
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let banner = window.find("library-file-bootstrap-error");
            assert!(banner.visible());
            let text = banner.label().unwrap();
            assert!(text.contains("bootstrap.json"), "{text}");
            assert!(text.contains("expected value"), "{text}");
        })
        .unwrap();
    }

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
                    .switch_library(dir.path().join("B.sqlite3"), window, cx)
                    .unwrap_err();
                assert!(err.to_string().contains("bootstrap.json"));
                assert_eq!(current_library(cx).as_ref(), Some(&old));
                assert_eq!(shell.reset_generation(), before);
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
            error.downcast_ref::<OpenError>(),
            Some(&OpenError::AlreadyExists { path: path.clone() })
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
    async fn a_new_library_passes_the_open_file_check() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(DEFAULT_FILE_NAME);
        create_library(path.clone()).await.unwrap();
        check_library(path).await.unwrap();
    }
}
