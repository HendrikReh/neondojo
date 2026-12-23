//! Create or open a SQLite library.

use crate::app_context::{DesktopAppContext, library_error_message};
use crate::i18n::{UiText, current_locale, flatten_task};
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
    ParentElement, PathPromptOptions, SharedString, Styled, TestSupportExt, Window,
    base::StyledExt,
    component::{WindowExt, checkbox::Checkbox},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::library::{Library, LibraryPreview, OpenError};
use neondojo_i18n::{I18n, Locale};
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

/// Inspect without creating a writer, taking ownership or running migrations.
pub async fn check_library(path: PathBuf) -> anyhow::Result<()> {
    Library::inspect(path).await.map(|_| ())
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
    Copying,
    Failed(String),
}

impl Phase {
    pub fn is_working(&self) -> bool {
        matches!(self, Self::Opening | Self::Copying)
    }

    /// The line the sheet shows for this phase.
    pub fn status(&self, locale: Locale) -> Option<String> {
        match self {
            Self::Idle => None,
            Self::Copying => Some(I18n::t(locale, "library-file", "copyProgress").to_owned()),
            Self::Opening => Some(I18n::t(locale, "library-file", "opening").to_owned()),
            Self::Failed(message) => Some(message.clone()),
        }
    }
}

#[derive(Clone, Debug)]
enum Check {
    Pending,
    Create,
    Ready(LibraryPreview),
    Failed(String),
}

impl Check {
    fn upgrade_from(&self) -> Option<i32> {
        match self {
            Self::Ready(preview) if preview.version < Library::schema_version() => {
                Some(preview.version)
            }
            _ => None,
        }
    }

    fn label(&self, locale: Locale) -> String {
        match self {
            Self::Pending => I18n::t(locale, "library-file", "inspect").to_owned(),
            Self::Create => I18n::t(locale, "library-file", "createHint").to_owned(),
            Self::Failed(message) => message.clone(),
            Self::Ready(info) => {
                let key = match info.owner {
                    Some(pid) if pid == std::process::id() => "active",
                    Some(_) => "locked",
                    None if self.upgrade_from().is_some() => "upgrade",
                    None => "compatible",
                };
                I18n::format(
                    locale,
                    "library-file",
                    key,
                    &[
                        ("version", info.version.into()),
                        ("pid", info.owner.unwrap_or_default().to_string().into()),
                    ],
                )
            }
        }
    }
}

struct Candidate {
    name: &'static str,
    path: PathBuf,
    check: Check,
}

pub struct LibraryFileSheet {
    pub phase: Phase,
    busy: ModalBusyLock,
    rows: Vec<Candidate>,
    selected: usize,
    local: bool,
    remember: bool,
    refresh_id: u64,
    installed_schema: Option<i32>,
}

impl LibraryFileSheet {
    fn new(ctx: &DesktopAppContext, busy: ModalBusyLock) -> Self {
        let config = &ctx.bootstrap;
        let local = config.local_build.is_some();
        let mut sheet = Self {
            phase: Phase::Idle,
            busy,
            rows: Vec::new(),
            selected: 0,
            local,
            remember: config.remember,
            refresh_id: 0,
            installed_schema: None,
        };
        if let Some(main) = &config.main_library {
            sheet.add("main", main.clone());
        }
        let dev = config.bootstrap_file.with_file_name("development.sqlite3");
        let index = sheet.add("development", dev);
        if local {
            sheet.selected = index;
        }
        if let Some(last) = &config.recent {
            sheet.add("recent", last.clone());
        }
        if let Some(current) = &config.library {
            sheet.selected = sheet.add("other", current.clone());
        }
        sheet
    }

    fn add(&mut self, name: &'static str, path: PathBuf) -> usize {
        if let Some(index) = self.rows.iter().position(|row| row.path == path) {
            return index;
        }
        if name == "other" {
            self.rows.retain(|row| row.name != "other");
        }
        self.rows.push(Candidate {
            name,
            path,
            check: Check::Pending,
        });
        self.rows.len() - 1
    }

    fn set_phase(&mut self, phase: Phase, cx: &mut Context<Self>) {
        self.busy.set_busy_cx(phase.is_working(), cx);
        self.phase = phase;
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if !cx.has_global::<TokioBridge>() {
            return;
        }
        self.refresh_id += 1;
        let request = self.refresh_id;
        self.set_phase(Phase::Idle, cx);
        if self.local {
            // Read the packaged capability without executing a second app.
            let task = TokioBridge::spawn_read(cx, async {
                let schema = tokio::fs::read_to_string(
                    "/Applications/NeonDojo.app/Contents/Resources/library-schema",
                )
                .await
                .ok()?;
                schema.trim().parse::<i32>().ok().filter(|v| *v > 0)
            });
            cx.spawn(async move |this, cx| {
                let value = task.await.ok().flatten();
                let _ = this.update(cx, |sheet, cx| {
                    if sheet.refresh_id == request {
                        sheet.installed_schema = value;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        for (index, row) in self.rows.iter_mut().enumerate() {
            row.check = Check::Pending;
            let path = row.path.clone();
            let development = row.name == "development";
            let task = TokioBridge::spawn_read(cx, Library::inspect(path.clone()));
            let locale = current_locale(cx);
            cx.spawn(async move |this, cx| {
                let result = flatten_task(locale, task.await);
                let _ = this.update(cx, |sheet, cx| {
                    if sheet.refresh_id != request {
                        return;
                    }
                    sheet.rows[index].check = match result {
                        Ok(preview) => Check::Ready(preview),
                        Err(error)
                            if development
                                && matches!(
                                    error.downcast_ref::<OpenError>(),
                                    Some(OpenError::Missing { .. })
                                ) =>
                        {
                            Check::Create
                        }
                        Err(error) => Check::Failed(error_message(current_locale(cx), &error)),
                    };
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn body(&self, entity: Entity<Self>, cx: &App) -> gpui_kit::AnyElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let t = |key| I18n::t(locale, "library-file", key);
        let problem = cx
            .global::<DesktopAppContext>()
            .bootstrap
            .problem_message(locale);
        let mut body = div()
            .id("library-file-body")
            .test_support()
            .v_flex()
            .gap(px(10.0))
            .when_some(problem, |this, problem| {
                this.child(
                    StatusBanner::new("library-file-bootstrap-error", BannerKind::Error, problem)
                        .palette(p),
                )
            })
            .child(
                div()
                    .text_body()
                    .text_color(p.muted)
                    .child(t(if self.local {
                        "developmentHint"
                    } else {
                        "help"
                    })),
            );
        for (index, row) in self.rows.iter().enumerate() {
            let selected = self.selected == index;
            let select = entity.clone();
            let status = row.check.label(locale);
            let name = t(row.name);
            let color = match &row.check {
                Check::Failed(_) => p.warning_text,
                Check::Ready(preview)
                    if preview.owner.is_some() || row.check.upgrade_from().is_some() =>
                {
                    p.warning_text
                }
                Check::Ready(_) => p.success_text,
                _ => p.muted,
            };
            body = body.child(
                dialog_card(p)
                    .v_flex()
                    .gap(px(4.0))
                    .when(selected, |card| card.border_color(p.accent).bg(p.selected))
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                ActionButton::new(SharedString::from(format!(
                                    "library-choice-{}",
                                    row.name
                                )))
                                .active(selected)
                                .disabled(self.phase.is_working())
                                .label(name)
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    select.update(cx, |sheet, cx| {
                                        sheet.selected = index;
                                        sheet.set_phase(Phase::Idle, cx);
                                    })
                                }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_meta()
                                    .text_color(color)
                                    .child(status),
                            ),
                    )
                    .child(
                        div()
                            .mono_font()
                            .text_meta()
                            .text_color(p.muted)
                            .child(row.path.display().to_string()),
                    ),
            );
        }
        let check = &self.rows[self.selected].check;
        if let Some(found) = check.upgrade_from() {
            let mut warning = library_error_message(
                locale,
                &OpenError::UpgradeRequired {
                    found,
                    supported: Library::schema_version(),
                },
            );
            if self.local {
                match self.installed_schema {
                    Some(version) if version < Library::schema_version() => {
                        warning.push(' ');
                        warning.push_str(&I18n::format(
                            locale,
                            "library-file",
                            "installedTooOld",
                            &[("version", version.into())],
                        ));
                    }
                    None => {
                        warning.push(' ');
                        warning.push_str(t("installedUnknown"));
                    }
                    _ => {}
                }
            }
            body = body.child(
                StatusBanner::new("library-upgrade-warning", BannerKind::Warning, warning)
                    .palette(p),
            );
        }
        if self.local {
            body = body.child(
                Checkbox::new("library-remember")
                    .label(t("remember"))
                    .checked(self.remember)
                    .on_change(move |&checked, _, cx| {
                        entity.update(cx, |sheet, cx| {
                            if !sheet.phase.is_working() {
                                sheet.remember = checked;
                                cx.notify();
                            }
                        })
                    }),
            );
        }
        body.when_some(self.phase.status(locale), |el, status| {
            let kind = if matches!(self.phase, Phase::Failed(_)) {
                BannerKind::Error
            } else {
                BannerKind::Info
            };
            el.child(StatusBanner::new("library-file-status", kind, status).palette(p))
        })
        .into_any_element()
    }

    fn footer(
        &self,
        entity: Entity<Self>,
        shell: Entity<AppShell>,
        cx: &App,
    ) -> gpui_kit::AnyElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let t = |key| I18n::t(locale, "library-file", key);
        let busy =
            self.phase.is_working() || cx.global::<DesktopAppContext>().connection.is_connecting();
        let check = &self.rows[self.selected].check;
        let upgrade = check.upgrade_from().is_some();
        let open = match check {
            Check::Create => true,
            Check::Ready(info) => info.owner.is_none() || info.owner == Some(std::process::id()),
            _ => false,
        };
        let button = |id: &'static str, key: &'static str, choice: Choice| {
            let sheet = entity.clone();
            let shell = shell.clone();
            ActionButton::new(id)
                .label(t(key))
                .palette(p)
                .disabled(busy)
                .on_click(move |_, window, cx| {
                    shell.update(cx, |shell, cx| {
                        shell.choose_library(choice, sheet.clone(), window, cx)
                    })
                })
        };
        let refresh = entity.clone();
        let key = if upgrade {
            "confirmUpgrade"
        } else if matches!(check, Check::Create) {
            "createDevelopment"
        } else {
            "use"
        };
        div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(
                ActionButton::new("library-refresh")
                    .label(t("refresh"))
                    .ghost()
                    .palette(p)
                    .disabled(busy)
                    .on_click(move |_, _, cx| refresh.update(cx, |s, cx| s.refresh(cx))),
            )
            .child(
                button("library-file-new", "newLibrary", Choice::Create).icon(ActionIconName::Add),
            )
            .child(button("library-file-open", "browse", Choice::Browse).icon(ActionIconName::Open))
            .child(
                button(
                    "library-open-copy",
                    if upgrade { "confirmCopy" } else { "copy" },
                    Choice::Copy,
                )
                .disabled(busy || !matches!(check, Check::Ready(_)))
                .tooltip(t("copyHint")),
            )
            .child(
                button("library-file-use", key, Choice::Open)
                    .disabled(busy || !open)
                    .when(upgrade, |button| button.danger())
                    .when(!upgrade, |button| button.primary()),
            )
            .into_any_element()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Create,
    Browse,
    Copy,
    Open,
}

fn current_library(cx: &App) -> Option<PathBuf> {
    cx.try_global::<DesktopAppContext>()
        .and_then(|ctx| ctx.bootstrap.library.clone())
}

impl AppShell {
    pub fn open_library_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_awaiting_startup_profile()
            || self.request_close_dirty_settings(window, cx)
            || window.has_active_dialog(cx)
        {
            return;
        }
        let busy = ModalBusyLock::new_entity(false, cx);
        let sheet =
            cx.new(|cx| LibraryFileSheet::new(cx.global::<DesktopAppContext>(), busy.clone()));
        sheet.update(cx, |s, cx| s.refresh(cx));
        let version = neondojo::api::version_info();
        let role = if sheet.read(cx).local {
            "local"
        } else {
            "installed"
        };
        let build = I18n::t(current_locale(cx), "library-file", role);
        let commit = version.commit.get(..8).unwrap_or_default();
        let config = ModalConfig::new(UiText::localized("library-file", "chooseTitle"))
            .subtitle(format!("NeonDojo {} · {build} {commit}", version.release))
            .size(ModalSize::Wide)
            .busy_lock(busy);
        let shell = cx.entity();
        let body = sheet.clone();
        open_modal_dialog(
            window,
            cx,
            config,
            move |_, cx| body.read(cx).body(body.clone(), cx),
            Some(move |_: &mut Window, cx: &mut App| {
                sheet.read(cx).footer(sheet.clone(), shell.clone(), cx)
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
        cx.update_global::<DesktopAppContext, _>(|ctx, _| ctx.select_library(library))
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
        if sheet.read(cx).phase.is_working()
            || !cx.update_global::<DesktopAppContext, _>(|context, _| context.can_select_library())
        {
            cx.notify();
            return;
        }
        let state = sheet.read(cx);
        let row = &state.rows[state.selected];
        let source = row.path.clone();
        let create_dev = choice == Choice::Open && matches!(row.check, Check::Create);
        let upgrade = row.check.upgrade_from();
        let remember = state.remember;
        let locale = current_locale(cx);
        let prompt: Pin<Box<dyn Future<Output = Option<PathBuf>>>> = match choice {
            Choice::Create | Choice::Copy => {
                let name = if choice == Choice::Copy {
                    "library-copy.sqlite3"
                } else {
                    DEFAULT_FILE_NAME
                };
                let path = cx.prompt_for_new_path(&LocalUiState::app_support_dir(), Some(name));
                Box::pin(async move { path.await.ok().and_then(Result::ok).flatten() })
            }
            Choice::Browse => {
                let paths = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(I18n::t(locale, "library-file", "openLibrary").into()),
                });
                Box::pin(async move {
                    paths
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .flatten()?
                        .into_iter()
                        .next()
                })
            }
            Choice::Open => Box::pin(std::future::ready(Some(source.clone()))),
        };
        sheet.update(cx, |s, cx| s.set_phase(Phase::Opening, cx));
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = prompt.await else {
                sheet.update(cx, |s, cx| s.set_phase(Phase::Idle, cx));
                return;
            };
            if choice == Choice::Browse {
                sheet.update(cx, |sheet, cx| {
                    sheet.selected = sheet.add("other", path);
                    sheet.refresh(cx);
                });
                return;
            }
            let already_connected = choice == Choice::Open
                && cx
                    .update(|_, cx| {
                        current_library(cx).as_ref() == Some(&path)
                            && cx.global::<DesktopAppContext>().connection.is_connected()
                    })
                    .unwrap_or(false);
            if !already_connected {
                let Ok(allowed) = this.update_in(cx, |shell, window, cx| {
                    shell.confirm_library_change(LibraryChange::Switch, window, cx)
                }) else {
                    return;
                };
                if !allowed.await {
                    sheet.update(cx, |s, cx| s.set_phase(Phase::Idle, cx));
                    return;
                }
            }
            let target = path.clone();
            if choice == Choice::Copy {
                sheet.update(cx, |s, cx| s.set_phase(Phase::Copying, cx));
            }
            let Ok(task) = cx.update(|_, cx| {
                TokioBridge::spawn_write(cx, async move {
                    if already_connected {
                        return Ok(());
                    }
                    if create_dev {
                        if let Some(parent) = target.parent() {
                            tokio::fs::create_dir_all(parent).await?;
                        }
                        return create_library(target).await;
                    }
                    if choice == Choice::Create {
                        return create_library(target).await;
                    }
                    if choice == Choice::Copy {
                        Library::copy_for_open(source, target.clone()).await?;
                    }
                    Library::open_selected(target, upgrade).await?.close().await
                })
            }) else {
                return;
            };
            let result = flatten_task(locale, task.await);
            let _ = this.update_in(cx, |shell, window, cx| {
                let switched = result.and_then(|()| {
                    cx.update_global::<DesktopAppContext, _>(|ctx, _| {
                        ctx.bootstrap.remember = remember
                    });
                    if already_connected {
                        return cx
                            .update_global::<DesktopAppContext, _>(|ctx, _| {
                                ctx.select_library(path)
                            })
                            .context("Could not save library selection");
                    }
                    shell.switch_library(path, window, cx)
                });
                match switched {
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
    fn selector_local_startup_asks_before_connecting_or_creating_a_library(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::app_context::{BootstrapConfig, resolve_bootstrap_from_path};
        use gpui_kit::test::TestWindowExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("bootstrap.json");
        let mut settings = BootstrapConfig::default();
        settings.library_path = Some(dir.path().join("main.sqlite3"));
        settings.save_atomic(&file).unwrap();
        let window = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            let startup = resolve_bootstrap_from_path(&file, &[]).for_local_build("build-a".into());
            cx.set_global(DesktopAppContext::new(startup));
            crate::open_main_window(dir.path().join("ui-state.json"), cx);
            cx.windows()[0]
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("library-choice-main").visible());
            assert!(window.find("library-choice-development").visible());
            assert!(window.find("library-open-copy").visible());
            assert!(window.find("library-remember").visible());
            assert!(matches!(
                cx.global::<DesktopAppContext>().connection,
                crate::app_context::BackendConnectionState::Idle
            ));
        })
        .unwrap();
        assert!(!dir.path().join("main.sqlite3").exists());
        assert!(!dir.path().join("development.sqlite3").exists());
    }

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
