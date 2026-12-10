//! About dialog version & engine information (formerly Extras → Version Info).
//!
//! Features:
//! - App logo, release/commit from `facade.version()` (sync, works even without DB),
//!   tagline, copyright, and license
//! - Independent GNUbg (`facade.check_gnubg`) capability check plus engine
//!   catalog inspection, which also reports the bundled NeonGammon
//! - Collapsible technical details with NeonGammon source commit link
//! - Copy diagnostics to clipboard (`cx.write_to_clipboard`)
//! - GitHub source link via `cx.open_url`

use crate::app_context::{BackendConnectionState, DesktopAppContext};
use crate::diagnostics::{
    DiagnosticsSnapshot, EngineDiagnostics, StorageDiagnostics, default_log_file_path,
    last_domain_error, redact_uri_passwords,
};
use crate::i18n::{current_locale, format_domain_error};
use crate::local_state::LocalUiState;
use crate::shell::{APP_COPYRIGHT, APP_LICENSE, format_about_version};
use crate::theme::{NeonTheme, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::icons::{ActionIconName, brand_logo};
use crate::workspaces::extras::spawn_facade_read;
use gpui_kit::{
    ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Task, TestSupportExt, Window,
    base::StyledExt, div, prelude::FluentBuilder, px,
};
use neondojo::api::VersionInfo as BackendVersionInfo;
use neondojo::settings::EngineInfo;
use neondojo_i18n::I18n;

pub const NEONDOJO_GITHUB_URL: &str = "https://github.com/HendrikReh/neondojo";

/// The source in TachiAI's engine name: `"TachiAI (BGBlitz 3.4.2, v6_192_nf)"`
/// gives `"BGBlitz 3.4.2, v6_192_nf"`.
pub fn tachiai_source(version: &str) -> String {
    version
        .strip_prefix("TachiAI (")
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or(version)
        .to_owned()
}

/// What a diagnostics report says about engine `id` of the engine list: its
/// version without the engine's name, and "Checking" while the list is still
/// loading (`engines` is `None`).
pub fn listed_engine_diagnostics(engines: Option<&[EngineInfo]>, id: &str) -> EngineDiagnostics {
    let listed = engines.map(|list| list.iter().find(|e| e.id == id && e.available));
    let version = listed
        .flatten()
        .and_then(|e| e.version.as_deref())
        .map(|version| match id {
            "tachiai" => tachiai_source(version),
            "puretd" => version
                .strip_prefix("PureTD (")
                .and_then(|rest| rest.strip_suffix(')'))
                .unwrap_or(version)
                .to_owned(),
            _ => version.to_owned(),
        });
    EngineDiagnostics {
        available: listed.flatten().is_some(),
        status: match listed {
            None => "Checking",
            Some(Some(_)) => "Ready",
            Some(None) => "Unavailable",
        }
        .into(),
        version,
        fork_url: None,
    }
}

/// Extracts a concise numeric version token (e.g. `"1.08.003"` or `"3.2.2"`)
/// from a full engine version details string.
pub fn short_engine_version(engine_id: &str, details: Option<&str>) -> Option<String> {
    let raw = details?.trim();
    if raw.is_empty() {
        return None;
    }
    let stripped = if engine_id == "gnubg" {
        raw.strip_prefix("GNU Backgammon")
            .or_else(|| raw.strip_prefix("GNUbg"))
            .unwrap_or(raw)
            .trim_start()
    } else if engine_id == "neongammon" {
        raw.strip_prefix("NeonGammon (native)")
            .or_else(|| raw.strip_prefix("NeonGammon"))
            .unwrap_or(raw)
            .trim_start()
    } else {
        raw
    };
    let token = stripped
        .split(|c: char| c.is_whitespace() || c == ';' || c == '(')
        .find(|tok| {
            let t = tok
                .strip_prefix('v')
                .or_else(|| tok.strip_prefix('V'))
                .unwrap_or(tok);
            t.chars().next().is_some_and(|c| c.is_ascii_digit()) && t.contains('.')
        })?;
    Some(token.to_string())
}

#[derive(Debug, Clone)]
enum CheckStatus<T> {
    Idle,
    Checking,
    Ready(T),
    Error(SharedString),
}

/// Complete GPUI About & Version Information view rendered inside the About dialog.
pub struct VersionInfoView {
    show_engines: bool,
    app_version: BackendVersionInfo,
    engines: Option<Vec<EngineInfo>>,
    gnubg_check: CheckStatus<String>,
    details_open: bool,
    copied_notice: bool,
    _gnubg_task: Option<Task<()>>,
    _engines_task: Option<Task<()>>,
}

impl VersionInfoView {
    pub fn new(
        app_version: BackendVersionInfo,
        show_engines: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            show_engines,
            app_version,
            engines: None,
            gnubg_check: CheckStatus::Idle,
            details_open: false,
            copied_notice: false,
            _gnubg_task: None,
            _engines_task: None,
        };
        view.refresh_all(cx);
        view
    }

    fn refresh_all(&mut self, cx: &mut Context<Self>) {
        if let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        {
            self.app_version = facade.version();
        }
        if self.show_engines {
            self.load_engines_catalog(cx);
            self.run_gnubg_check(cx);
        }
    }

    fn load_engines_catalog(&mut self, cx: &mut Context<Self>) {
        let Some(read_task) =
            spawn_facade_read(cx, move |facade| async move { facade.list_engines().await })
        else {
            return;
        };
        self._engines_task = Some(cx.spawn(async move |this, cx| {
            // A failed read lists no engine, so no row stays on "Loading …".
            let catalog = match read_task.await {
                Ok(Ok(catalog)) => catalog,
                _ => Vec::new(),
            };
            let _ = this.update(cx, |v, cx| {
                v.engines = Some(catalog);
                cx.notify();
            });
        }));
    }

    /// Runs an independent GNUbg capability check (`facade.check_gnubg`).
    fn run_gnubg_check(&mut self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let fallback_bin = cx
            .try_global::<DesktopAppContext>()
            .map(|ctx| ctx.bootstrap.gnubg_binary.clone())
            .unwrap_or_else(|| "gnubg".into());
        let Some(read_task) = spawn_facade_read(cx, move |facade| async move {
            let (path, threads) = match facade.get_settings().await {
                Ok(s) => (s.gnubg_path, s.gnubg_threads),
                Err(_) => (fallback_bin, None),
            };
            facade.check_gnubg(path, threads).await
        }) else {
            return;
        };
        self.gnubg_check = CheckStatus::Checking;
        cx.notify();

        self._gnubg_task = Some(cx.spawn(async move |this, cx| {
            let Ok(res) = read_task.await else {
                return;
            };
            let _ = this.update(cx, |v, cx| {
                v.gnubg_check = match res {
                    Ok(resp) => CheckStatus::Ready(resp.version),
                    Err(err) => CheckStatus::Error(format_domain_error(locale, &err).into()),
                };
                cx.notify();
            });
        }));
    }

    fn gnubg_info(&self) -> (bool, Option<String>) {
        match &self.gnubg_check {
            CheckStatus::Ready(ver) => (true, Some(ver.clone())),
            _ => {
                let eng = self
                    .engines
                    .as_ref()
                    .and_then(|list| list.iter().find(|e| e.id == "gnubg"));
                match eng {
                    Some(e) if e.available => (true, e.version.clone()),
                    _ => (false, None),
                }
            }
        }
    }

    /// The bundled native engine: no separate install check, the engine list
    /// probe already loads and verifies its assets.
    fn native_info(&self) -> (bool, Option<String>, Option<(String, String)>) {
        let eng = self
            .engines
            .as_ref()
            .and_then(|list| list.iter().find(|e| e.id == "neongammon"));
        match eng {
            Some(e) if e.available => (
                true,
                e.version.clone(),
                e.fork
                    .as_ref()
                    .map(|f| (f.repository.to_string(), f.revision.to_string())),
            ),
            _ => (false, None, None),
        }
    }

    /// Whether TachiAI is available, and its source: the BGBlitz version and
    /// weight set it reads (`"BGBlitz 3.4.2, v6_192_nf"`).
    fn tachiai_info(&self) -> (bool, Option<String>) {
        let engine = self
            .engines
            .as_ref()
            .and_then(|list| list.iter().find(|e| e.id == "tachiai"));
        match engine {
            Some(e) if e.available => (true, e.version.as_deref().map(tachiai_source)),
            _ => (false, None),
        }
    }

    /// Whether PureTD weights are available, and its reported version string.
    fn puretd_info(&self) -> (bool, Option<String>) {
        let engine = self
            .engines
            .as_ref()
            .and_then(|list| list.iter().find(|e| e.id == "puretd"));
        match engine {
            Some(e) if e.available => (true, e.version.clone()),
            _ => (false, None),
        }
    }

    fn copy_diagnostics(&mut self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let (gnubg_avail, gnubg_details) = self.gnubg_info();
        let (native_avail, native_details, fork) = self.native_info();
        let fork_url = fork
            .as_ref()
            .map(|(repo, rev)| format!("https://github.com/{repo}/commit/{rev}"));
        let commit =
            (!self.app_version.commit.is_empty()).then(|| self.app_version.commit.to_string());
        let storage = match cx.try_global::<DesktopAppContext>() {
            Some(ctx) => match &ctx.connection {
                BackendConnectionState::Idle => StorageDiagnostics {
                    mode: ctx.bootstrap.storage_mode().into(),
                    health: "Idle".into(),
                    target_redacted: Some(ctx.bootstrap.library_display_path()),
                    error_redacted: None,
                },
                BackendConnectionState::Connecting => StorageDiagnostics {
                    mode: ctx.bootstrap.storage_mode().into(),
                    health: "Connecting".into(),
                    target_redacted: Some(ctx.bootstrap.library_display_path()),
                    error_redacted: None,
                },
                BackendConnectionState::Connected { .. } => StorageDiagnostics {
                    mode: ctx.bootstrap.storage_mode().into(),
                    health: "Connected".into(),
                    target_redacted: Some(ctx.bootstrap.library_display_path()),
                    error_redacted: None,
                },
                BackendConnectionState::Failed {
                    library_path,
                    message,
                    ..
                } => StorageDiagnostics {
                    mode: ctx.bootstrap.storage_mode().into(),
                    health: "Failed".into(),
                    target_redacted: Some(redact_uri_passwords(library_path)),
                    error_redacted: Some(redact_uri_passwords(message)),
                },
            },
            None => StorageDiagnostics {
                mode: "SQLite library".into(),
                health: "Unavailable".into(),
                target_redacted: None,
                error_redacted: None,
            },
        };
        let local = cx.try_global::<LocalUiState>();
        let tracked_bulk_job_ids = local
            .map(|s| s.library.bulk_analysis_jobs.keys().copied().collect())
            .unwrap_or_default();
        let active_play_session_id = local.and_then(|s| s.play_session_id);
        let snapshot = DiagnosticsSnapshot {
            app_release: self.app_version.release.to_string(),
            app_commit: commit,
            storage,
            gnubg: EngineDiagnostics {
                available: gnubg_avail,
                status: if gnubg_avail {
                    "Ready".into()
                } else {
                    "Unavailable".into()
                },
                version: gnubg_details,
                fork_url: None,
            },
            neongammon: EngineDiagnostics {
                available: native_avail,
                status: if native_avail {
                    "Ready".into()
                } else {
                    "Unavailable".into()
                },
                version: native_details,
                fork_url,
            },
            tachiai: listed_engine_diagnostics(self.engines.as_deref(), "tachiai"),
            puretd: listed_engine_diagnostics(self.engines.as_deref(), "puretd"),
            active_analysis_jobs: 0,
            tracked_bulk_job_ids,
            active_play_session_id,
            last_domain_error: last_domain_error(),
            log_file_path: default_log_file_path(),
        };
        let text = snapshot.format_report(locale);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied_notice = true;
        cx.notify();
    }
}

impl Render for VersionInfoView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let entity = cx.entity().clone();

        let commit_opt = (!self.app_version.commit.is_empty()).then_some(self.app_version.commit);
        let version_heading = format_about_version(&self.app_version);
        let tagline = I18n::t(locale, "app", "about.tagline");

        let (gnubg_avail, gnubg_details) = self.gnubg_info();
        let gnubg_short = short_engine_version("gnubg", gnubg_details.as_deref());
        let gnubg_checking = matches!(self.gnubg_check, CheckStatus::Checking);

        let (native_avail, native_details, fork) = self.native_info();
        let (tachiai_avail, tachiai_source) = self.tachiai_info();
        let (puretd_avail, puretd_version) = self.puretd_info();
        // The details name PureTD's version as the copied report does.
        let puretd_detail = listed_engine_diagnostics(self.engines.as_deref(), "puretd").version;
        let native_short = short_engine_version("neongammon", native_details.as_deref());
        // Both rows come from the engine list.
        let engines_checking = self.engines.is_none();
        let fork_url = fork
            .as_ref()
            .map(|(repo, rev)| format!("https://github.com/{repo}/commit/{rev}"));

        let status_badge = |avail: bool, checking: bool| {
            let (bg, fg, label) = if checking {
                (
                    p.surface_alt,
                    p.muted,
                    I18n::t(locale, "app", "versions.loading"),
                )
            } else if avail {
                (
                    p.success_bg,
                    p.success_text,
                    I18n::t(locale, "version-info", "available"),
                )
            } else {
                (
                    p.surface_alt,
                    p.muted,
                    I18n::t(locale, "app", "versions.unavailable"),
                )
            };
            div()
                .text_meta()
                .font_weight(FontWeight::MEDIUM)
                .px(px(8.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .bg(bg)
                .text_color(fg)
                .child(label)
        };

        let ent_gnubg = entity.clone();
        let ent_details = entity.clone();
        let ent_copy = entity.clone();
        let show_engines = self.show_engines;

        div()
            .id("about-modal-body")
            .test_support()
            .v_flex()
            .gap(px(12.0))
            // App identity header: logo + version/commit + GitHub link
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(brand_logo(28.0))
                            .child(
                                div()
                                    .id("about-modal-version")
                                    .aria_label(version_heading.clone())
                                    .test_support()
                                    .text_subject()
                                    .text_color(p.text)
                                    .child(version_heading),
                            ),
                    )
                    .child(
                        ActionButton::new("version-open-github")
                            .icon(ActionIconName::Link)
                            .label("GitHub")
                            .ghost()
                            .palette(p)
                            .on_click(|_, _, cx| {
                                cx.open_url(NEONDOJO_GITHUB_URL);
                            }),
                    ),
            )
            // Localized app tagline
            .child(
                div()
                    .id("about-modal-tagline")
                    .aria_label(tagline)
                    .test_support()
                    .text_body()
                    .text_color(p.muted)
                    .child(tagline),
            )
            // Version & engine details
            .child(
                div()
                    .id("version-info-view")
                    .test_support()
                    .v_flex()
                    .gap(px(10.0))
                    .when(show_engines, |this| {
                        this.child(
                            div()
                                .v_flex()
                                .gap(px(6.0))
                                .p(px(12.0))
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(p.border)
                                .bg(p.surface_alt)
                                // GNUbg row
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .justify_between()
                                        .pb(px(6.0))
                                        .border_b_1()
                                        .border_color(p.border)
                                        .child(
                                            div()
                                                .text_label()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.text)
                                                .child("GNU Backgammon"),
                                        )
                                        .child(
                                            div()
                                                .h_flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .when_some(gnubg_short, |this, ver| {
                                                    this.child(
                                                        div()
                                                            .mono_font()
                                                            .text_body()
                                                            .text_color(p.text)
                                                            .child(ver),
                                                    )
                                                })
                                                .child(status_badge(gnubg_avail, gnubg_checking))
                                                .child(
                                                    ActionButton::new("version-check-gnubg")
                                                        .icon(ActionIconName::Refresh)
                                                        .tooltip(I18n::t(
                                                            locale,
                                                            "app",
                                                            "versions.retry",
                                                        ))
                                                        .ghost()
                                                        .dense_nav()
                                                        .disabled(gnubg_checking)
                                                        .palette(p)
                                                        .on_click(move |_, _, cx| {
                                                            ent_gnubg.update(cx, |v, cx| {
                                                                v.run_gnubg_check(cx)
                                                            });
                                                        }),
                                                ),
                                        ),
                                )
                                // NeonGammon row: bundled with the app.
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .py(px(6.0))
                                        .border_b_1()
                                        .border_color(p.border)
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_label()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.text)
                                                .child("NeonGammon"),
                                        )
                                        .child(
                                            div()
                                                .h_flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .min_w_0()
                                                .when_some(native_short, |this, ver| {
                                                    this.child(
                                                        div()
                                                            .min_w_0()
                                                            .truncate()
                                                            .mono_font()
                                                            .text_body()
                                                            .text_color(p.text)
                                                            .child(ver),
                                                    )
                                                })
                                                .child(status_badge(
                                                    native_avail,
                                                    engines_checking,
                                                )),
                                        ),
                                )
                                // TachiAI row: the evaluator and the BGBlitz install it reads.
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .py(px(6.0))
                                        .border_b_1()
                                        .border_color(p.border)
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_label()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.text)
                                                .child("TachiAI"),
                                        )
                                        .child(
                                            div()
                                                .h_flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .min_w_0()
                                                .when_some(
                                                    tachiai_source.clone(),
                                                    |this, source| {
                                                        this.child(
                                                            div()
                                                                .min_w_0()
                                                                .truncate()
                                                                .mono_font()
                                                                .text_body()
                                                                .text_color(p.text)
                                                                .child(source),
                                                        )
                                                    },
                                                )
                                                .child(status_badge(
                                                    tachiai_avail,
                                                    engines_checking,
                                                )),
                                        ),
                                )
                                // PureTD
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .pt(px(6.0))
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_label()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.text)
                                                .child("PureTD"),
                                        )
                                        .child(
                                            div()
                                                .h_flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .min_w_0()
                                                .when_some(puretd_version, |this, version| {
                                                    this.child(
                                                        div()
                                                            .min_w_0()
                                                            .truncate()
                                                            .mono_font()
                                                            .text_body()
                                                            .text_color(p.text)
                                                            .child(version),
                                                    )
                                                })
                                                .child(status_badge(
                                                    puretd_avail,
                                                    engines_checking,
                                                )),
                                        ),
                                ),
                        )
                        // Independent check errors
                        .when_some(
                            match &self.gnubg_check {
                                CheckStatus::Error(err) => Some(format!("GNU Backgammon: {err}")),
                                _ => None,
                            },
                            |this, msg| {
                                this.child(
                                    StatusBanner::new(
                                        "version-gnubg-error",
                                        BannerKind::Warning,
                                        msg,
                                    )
                                    .palette(p),
                                )
                            },
                        )
                    })
                    // Technical details
                    .child(
                        div()
                            .v_flex()
                            .gap(px(8.0))
                            .p(px(12.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.surface_alt)
                            .child(
                                crate::ui::disclosure_toggle(
                                    "version-details-toggle",
                                    I18n::t(locale, "version-info", "details"),
                                    self.details_open,
                                )
                                .on_click(move |&next, _, cx| {
                                    ent_details.update(cx, |v, cx| {
                                        v.details_open = next;
                                        cx.notify();
                                    });
                                }),
                            )
                            .when(self.details_open, |this| {
                                this.child(
                                    div()
                                        .id("version-details-content")
                                        .test_support()
                                        .v_flex()
                                        .gap(px(4.0))
                                        .max_h(px(220.0))
                                        .overflow_y_scroll()
                                        .pt(px(6.0))
                                        .border_t_1()
                                        .border_color(p.border)
                                        .text_meta()
                                        .text_color(p.muted)
                                        .child(div().mono_font().child(format!(
                                            "{}: {}",
                                            I18n::t(locale, "version-info", "appVersion"),
                                            self.app_version.release
                                        )))
                                        .when_some(commit_opt, |d, c| {
                                            d.child(div().mono_font().child(format!(
                                                "{}: {c}",
                                                I18n::t(locale, "version-info", "appCommit")
                                            )))
                                        })
                                        .when(show_engines, |d| {
                                            d.when_some(gnubg_details.clone(), |d, g| {
                                                d.child(
                                                    div()
                                                        .mono_font()
                                                        .child(format!("GNU Backgammon: {g}")),
                                                )
                                            })
                                            .when_some(native_details.clone(), |d, s| {
                                                d.child(div().mono_font().child(s))
                                            })
                                            .when_some(tachiai_source.clone(), |d, s| {
                                                d.child(
                                                    div()
                                                        .mono_font()
                                                        .child(format!("TachiAI: {s}")),
                                                )
                                            })
                                            .when_some(puretd_detail.clone(), |d, s| {
                                                d.child(
                                                    div().mono_font().child(format!("PureTD: {s}")),
                                                )
                                            })
                                            .when_some(fork_url.clone(), |d, url| {
                                                let label = fork
                                                    .as_ref()
                                                    .map(|(repo, rev)| {
                                                        format!(
                                                            "{repo} {}",
                                                            &rev[..rev.len().min(10)]
                                                        )
                                                    })
                                                    .unwrap_or_else(|| url.clone());
                                                d.child(
                                                    div()
                                                        .h_flex()
                                                        .flex_wrap()
                                                        .items_center()
                                                        .gap(px(8.0))
                                                        .child(I18n::t(
                                                            locale,
                                                            "app",
                                                            "versions.neongammonSource",
                                                        ))
                                                        .child(
                                                            gpui_kit::base::Link::new(
                                                                "version-open-fork-url",
                                                            )
                                                            .href(url)
                                                            .open_with(|url, _, _, cx| {
                                                                cx.open_url(url)
                                                            })
                                                            .accessibility_label(label.clone())
                                                            .cursor_pointer()
                                                            .text_color(p.accent)
                                                            .child(label),
                                                        ),
                                                )
                                            })
                                        }),
                                )
                            }),
                    )
                    // Copy diagnostics strip
                    .when(show_engines, |this| {
                        this.child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap(px(12.0))
                                .child(
                                    ActionButton::new("version-copy-btn")
                                        .icon(ActionIconName::Copy)
                                        .label(I18n::t(locale, "version-info", "copy"))
                                        .palette(p)
                                        .on_click(move |_, _, cx| {
                                            ent_copy.update(cx, |v, cx| v.copy_diagnostics(cx));
                                        }),
                                )
                                .when(self.copied_notice, |this| {
                                    this.child(
                                        div()
                                            .text_meta()
                                            .text_color(p.success_text)
                                            .child(I18n::t(locale, "version-info", "copied")),
                                    )
                                }),
                        )
                    }),
            )
            // Copyright & license footer
            .child(
                div()
                    .v_flex()
                    .gap(px(2.0))
                    .pt(px(6.0))
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .id("about-modal-copyright")
                            .aria_label(APP_COPYRIGHT)
                            .test_support()
                            .text_meta()
                            .text_color(p.muted)
                            .child(APP_COPYRIGHT),
                    )
                    .child(
                        div()
                            .id("about-modal-license")
                            .aria_label(APP_LICENSE)
                            .test_support()
                            .text_meta()
                            .text_color(p.muted)
                            .child(APP_LICENSE),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tachiai_source_names_bgblitz() {
        assert_eq!(
            tachiai_source("TachiAI (BGBlitz 3.4.2, v6_192_nf)"),
            "BGBlitz 3.4.2, v6_192_nf"
        );
        assert_eq!(tachiai_source("other"), "other");
    }

    #[test]
    fn listed_engine_diagnostics_reports_loading_version_and_absence() {
        let engine = |id: &str, version: Option<&str>| EngineInfo {
            id: id.into(),
            name: id.into(),
            available: version.is_some(),
            version: version.map(str::to_owned),
            fork: None,
            plies: Vec::new(),
            max_parallel_threads: None,
        };
        let loading = listed_engine_diagnostics(None, "tachiai");
        assert_eq!(
            (loading.available, loading.status.as_str()),
            (false, "Checking")
        );

        let list = [
            engine("neongammon", Some("NeonGammon 4.1.0; model abcd")),
            engine("tachiai", Some("TachiAI (BGBlitz 3.4.2, v6_192_nf)")),
            engine("puretd", Some("PureTD (0.1.0)")),
        ];
        let tachiai = listed_engine_diagnostics(Some(&list), "tachiai");
        assert_eq!(
            (tachiai.available, tachiai.status.as_str()),
            (true, "Ready")
        );
        assert_eq!(tachiai.version.as_deref(), Some("BGBlitz 3.4.2, v6_192_nf"));
        let puretd = listed_engine_diagnostics(Some(&list), "puretd");
        assert_eq!(puretd.version.as_deref(), Some("0.1.0"));

        let missing = [engine("tachiai", None)];
        let absent = listed_engine_diagnostics(Some(&missing), "tachiai");
        assert_eq!(
            (absent.available, absent.status.as_str()),
            (false, "Unavailable")
        );
        assert_eq!(absent.version, None);
    }

    #[test]
    fn extracts_short_engine_version() {
        assert_eq!(
            short_engine_version("gnubg", Some("GNU Backgammon 1.08.003 (macOS)")).as_deref(),
            Some("1.08.003")
        );
        assert_eq!(
            short_engine_version("neongammon", Some("NeonGammon 4.1.0; model abcd")).as_deref(),
            Some("4.1.0")
        );
        assert_eq!(
            short_engine_version("neongammon", Some("NeonGammon (native) 4.1.0; model abcd"))
                .as_deref(),
            Some("4.1.0")
        );
        assert_eq!(
            crate::review::engine_display_name("neongammon"),
            "NeonGammon"
        );
    }
}
