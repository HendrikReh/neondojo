//! NeonDojo native macOS desktop shell built on GPUI (`gpui-kit`).

pub mod anki_webview;
pub mod app_context;
pub mod assets;
pub mod command_palette;
pub mod decision_review;
pub mod diagnostics;
pub mod events;
mod exit_guard;
pub mod i18n;
pub mod keybindings;
pub mod local_state;
pub mod review;
pub mod settings;
pub mod shell;
pub mod theme;
pub mod tokio_bridge;
pub mod ui;
pub mod workspaces;

use app_context::{DesktopAppContext, resolve_bootstrap_config, shutdown_core_runtime};
use assets::NeonAssets;
use gpui_kit::{
    App, AppContext, BorrowAppContext, Bounds, Pixels, TitlebarOptions, WindowBounds,
    WindowOptions, point, px, size,
};
use i18n::init_locale;
use keybindings::{
    CloseWindow, Hide, HideOthers, MenuState, MinimizeWindow, NewWindow, Quit, ShowAll, ZoomWindow,
    install_app_menus, register_keybindings,
};
use local_state::{LocalUiState, WindowBoundsPref};
use neondojo_i18n::Locale;
use shell::AppShell;
use theme::{NeonTheme, ResolvedMode};
use tokio_bridge::TokioBridge;

/// Initializes NeonDojo's global state, live `neondojo-i18n` locale, Finder-safe
/// bootstrap context, theme projection, keyboard actions, and native macOS menu bar.
pub fn configure_app(state: LocalUiState, system_dark: bool, cx: &mut App) {
    let locale = Locale::parse(&state.locale);
    let palette_id = state.appearance.theme;
    let mode = state.appearance.mode;
    let bootstrap = resolve_bootstrap_config(&state);

    init_locale(locale, cx);
    let mut app_ctx = DesktopAppContext::new(bootstrap);
    app_ctx.board_config.board_theme = state.board_theme.clone();
    app_ctx.board_config.move_preview_arrow_color = state.move_preview_arrow_color.clone();
    app_ctx.board_config.move_preview_arrow_opacity = state.move_preview_arrow_opacity;
    cx.set_global(app_ctx);
    cx.set_global(neondojo_board::BoardAtlasGeneration::default());
    cx.set_global(state);
    NeonTheme::init(palette_id, mode, system_dark, cx);
    register_keybindings(cx);
    // Deferred: an action dispatched from a window arrives while that window is
    // borrowed, and the exit guards need to update it.
    cx.on_action(|_: &Quit, cx| {
        cx.defer(|cx| {
            if exit_guard::may_quit(cx) {
                exit_guard::quit(cx);
            }
        });
    });
    cx.on_action(|_: &Hide, cx| {
        cx.hide();
    });
    cx.on_action(|_: &HideOthers, cx| {
        cx.hide_other_apps();
    });
    cx.on_action(|_: &ShowAll, cx| {
        cx.unhide_other_apps();
    });
    cx.on_action(|_: &CloseWindow, cx| {
        if let Some(win) = cx.active_window() {
            exit_guard::request_close(win, cx);
        }
    });
    cx.on_action(|_: &MinimizeWindow, cx| {
        if let Some(win) = cx.active_window() {
            let _ = win.update(cx, |_, window, _| window.minimize_window());
        }
    });
    cx.on_action(|_: &ZoomWindow, cx| {
        if let Some(win) = cx.active_window() {
            let _ = win.update(cx, |_, window, _| window.zoom_window());
        }
    });
    // ⌘Q, Quit, Dock Quit and macOS logout/restart shut the backend down before
    // quitting (`exit_guard::quit`). This hook remains as a fallback if GPUI
    // ever terminates directly without going through `exit_guard`.
    exit_guard::install_macos_termination_hook(cx);
    cx.on_app_quit(|cx| {
        LocalUiState::flush_pending_saves();
        let runtime = cx
            .has_global::<DesktopAppContext>()
            .then(|| {
                cx.update_global::<DesktopAppContext, _>(|ctx, _| ctx.take_runtime_for_shutdown())
            })
            .flatten();
        let tokio_handle = cx
            .try_global::<TokioBridge>()
            .map(|_| TokioBridge::handle(cx));
        async move {
            if let Some(runtime) = runtime {
                if let Some(handle) = tokio_handle {
                    let _ = handle.spawn(shutdown_core_runtime(runtime)).await;
                } else {
                    runtime.shutdown_token().cancel();
                }
            }
        }
    })
    .detach();
    install_app_menus(
        cx,
        &MenuState {
            locale,
            palette: palette_id,
            mode,
            ..MenuState::default()
        },
    );
}

/// Keep the windowed review layout usable on small desktops and give it room on larger ones.
fn initial_window_bounds(usable: Bounds<Pixels>) -> Bounds<Pixels> {
    let preferred = usable
        .size
        .map(|length| (length * 0.85).round())
        .max(&size(px(1440.), px(900.)));
    Bounds::centered_at(usable.center(), preferred.min(&usable.size))
}

/// GPUI reports outer frames but creates titled macOS windows with content sizes.
fn saved_window_content_size(saved: WindowBoundsPref) -> gpui_kit::Size<Pixels> {
    #[cfg(target_os = "macos")]
    if let Some(main_thread) = objc2::MainThreadMarker::new() {
        use objc2_app_kit::{NSWindow, NSWindowStyleMask};
        use objc2_foundation::{NSPoint, NSRect, NSSize};

        let frame = NSRect::new(
            NSPoint::ZERO,
            NSSize::new(saved.width.into(), saved.height.into()),
        );
        let content = NSWindow::contentRectForFrameRect_styleMask(
            frame,
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Resizable
                | NSWindowStyleMask::Miniaturizable,
            main_thread,
        );
        return size(
            px(content.size.width as f32),
            px(content.size.height as f32),
        );
    }
    size(px(saved.width), px(saved.height))
}

/// Resolves the initial [`WindowBounds`] from persisted [`LocalUiState::window_bounds`],
/// using the primary display’s usable area for a first launch.
pub fn resolve_initial_window_bounds(state: &LocalUiState, cx: &App) -> WindowBounds {
    if let Some(saved) = state.window_bounds.and_then(WindowBoundsPref::sanitized) {
        let rect = Bounds::new(
            point(px(saved.x), px(saved.y)),
            saved_window_content_size(saved),
        );
        if saved.maximized {
            WindowBounds::Maximized(rect)
        } else {
            WindowBounds::Windowed(rect)
        }
    } else {
        let bounds = cx.primary_display().map_or_else(
            || Bounds::new(Default::default(), size(px(1440.), px(900.))),
            |display| initial_window_bounds(display.visible_bounds()),
        );
        WindowBounds::Windowed(bounds)
    }
}

/// Opens the primary NeonDojo desktop window, reusing the active [`LocalUiState`]
/// and [`DesktopAppContext`] when reopening after `⌘W` / red-button close.
fn open_main_window(persist_path: std::path::PathBuf, cx: &mut App) {
    let state = cx.try_global::<LocalUiState>().cloned().unwrap_or_default();
    let window_bounds = resolve_initial_window_bounds(&state, cx);
    let options = WindowOptions {
        window_bounds: Some(window_bounds),
        titlebar: Some(TitlebarOptions {
            title: Some("NeonDojo".into()),
            ..TitlebarOptions::default()
        }),
        window_min_size: Some(size(px(1200.), px(720.))),
        ..WindowOptions::default()
    };

    let appearance = state.appearance;
    let should_boot = cx
        .try_global::<DesktopAppContext>()
        .is_none_or(|ctx| !ctx.connection.is_connected() && !ctx.connection.is_connecting());

    gpui_kit::open_window(options, cx, move |window, cx| {
        let system_dark = ResolvedMode::from_window_appearance(window.appearance()).is_dark();
        NeonTheme::set(appearance.theme, appearance.mode, system_dark, cx);
        cx.new(|cx| {
            let bounds_path = persist_path.clone();
            cx.observe_window_bounds(window, move |_, window, cx| {
                let (bounds, maximized) = match window.window_bounds() {
                    WindowBounds::Windowed(b) => (b, false),
                    WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => (b, true),
                };
                let pref = WindowBoundsPref {
                    x: f32::from(bounds.origin.x),
                    y: f32::from(bounds.origin.y),
                    width: f32::from(bounds.size.width),
                    height: f32::from(bounds.size.height),
                    maximized,
                };
                if let Some(sanitized) = pref.sanitized()
                    && cx.has_global::<LocalUiState>()
                {
                    let mut updated = None;
                    cx.update_global::<LocalUiState, _>(|state, _| {
                        if state.window_bounds != Some(sanitized) {
                            state.window_bounds = Some(sanitized);
                            updated = Some(state.clone());
                        }
                    });
                    if let Some(state) = updated {
                        state.save_debounced(&bounds_path);
                    }
                }
            })
            .detach();

            let mut shell = AppShell::new(Some(persist_path), window, cx);
            if should_boot {
                shell.boot_backend_async(window, cx);
            }
            shell
        })
    })
    .expect("open NeonDojo desktop window");
}

/// Launches the NeonDojo native GPUI desktop application.
pub fn run() {
    let state_path = LocalUiState::default_path();
    let initial_state = LocalUiState::load_or_default(&state_path);

    let reopen_path = state_path.clone();
    let app = gpui_kit::application().with_assets(NeonAssets);
    app.on_reopen(move |cx| {
        if cx.windows().is_empty() {
            open_main_window(reopen_path.clone(), cx);
        } else {
            cx.activate(true);
        }
    });
    app.run(move |cx: &mut App| {
        gpui_kit::init(cx);
        TokioBridge::init(cx).expect("initialize Tokio runtime for NeonDojo");
        configure_app(initial_state.clone(), false, cx);

        let new_window_path = state_path.clone();
        cx.on_action(move |_: &NewWindow, cx| {
            if cx.windows().is_empty() {
                open_main_window(new_window_path.clone(), cx);
            } else {
                cx.activate(true);
            }
        });

        open_main_window(state_path.clone(), cx);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{current_locale, set_locale};
    use crate::review::cube_details::{
        CubeDecisionDetailsView, CubeEquityUnit, CubeEvaluationData,
    };
    use crate::review::move_explanation::{MoveExplanationView, explain_checker_plays};
    use crate::review::move_history_row::{AssessmentSource, MoveAssessmentBadge, MoveHistoryRow};
    use crate::review::preview_controls::PreviewBoardControls;
    use crate::settings::draft_guard::SettingsCategory;
    use crate::shell::{AppNotice, AppResetEvent, AppView, WorkspaceId};
    use crate::theme::{NeonPalette, NeonPaletteId, ThemeMode};
    use crate::ui::banners::BannerKind;
    use gpui_kit::{
        IntoElement, ParentElement, Render, Styled,
        base::StyledExt,
        component::{WindowExt, theme::Theme},
        div, px,
        test::TestWindowExt,
    };
    use neondojo::model::MoveSeverity;
    use neondojo_board::BoardViewMode;
    use neondojo_i18n::AppError;
    use neondojo_rules::backgammon::initial_board;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    };
    use std::time::Duration;
    use tempfile::tempdir;

    #[gpui_kit::test]
    async fn all_six_palettes_apply_to_gpui_theme_and_meet_wcag_contrast(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        for &palette_id in NeonPaletteId::ALL {
            for &resolved_mode in ResolvedMode::ALL {
                let theme_mode = match resolved_mode {
                    ResolvedMode::Light => ThemeMode::Light,
                    ResolvedMode::Dark => ThemeMode::Dark,
                };
                cx.update(|cx| {
                    NeonTheme::set(palette_id, theme_mode, resolved_mode.is_dark(), cx);
                    let expected = NeonPalette::resolve(palette_id, resolved_mode);
                    let active = NeonTheme::current_palette(cx);
                    assert_eq!(active, expected);

                    let gpui_theme = Theme::global(cx);
                    assert_eq!(gpui_theme.colors.background, expected.bg);
                    assert_eq!(gpui_theme.colors.foreground, expected.text);
                    assert_eq!(gpui_theme.colors.primary, expected.accent);
                    assert_eq!(gpui_theme.colors.input, expected.control_border);

                    for (surface_name, surface_hex) in [
                        ("bg", expected.bg_hex),
                        ("surface", expected.surface_hex),
                        ("surface_alt", expected.surface_alt_hex),
                    ] {
                        let ratio = expected.control_border_hex.contrast_ratio(surface_hex);
                        assert!(
                            ratio >= 3.0,
                            "{:?}/{:?} control_border vs {surface_name} contrast {ratio:.2} < 3.0",
                            palette_id,
                            resolved_mode
                        );
                    }
                });
            }
        }
    }

    #[gpui_kit::test]
    async fn home_browses_for_files_and_resumes_the_saved_move(cx: &mut gpui_kit::TestAppContext) {
        let selection = crate::local_state::WorkspaceSelection {
            match_id: uuid::Uuid::new_v4(),
            game_no: 3,
            position_id: Some(uuid::Uuid::new_v4()),
            ply: Some(42),
            decision_no: None,
        };
        let (window, shell) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                configure_app(
                    LocalUiState {
                        workspace_selection: Some(selection),
                        ..LocalUiState::default()
                    },
                    false,
                    cx,
                );
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| AppShell::new(None, window, cx))
                })
            })
            .unwrap();

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("home-match-drop-zone", cx);
        })
        .unwrap();
        cx.simulate_path_prompt_response(|options| {
            assert!(options.files && options.multiple && !options.directories);
            None
        });
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            assert_eq!(shell.read(cx).active_view(), AppView::Home);
            window.click("home-resume-analysis", cx);
            assert_eq!(
                shell.read(cx).active_view(),
                AppView::Workspace(WorkspaceId::Analysis)
            );
            let analysis = shell.read(cx).analysis_workspace().unwrap();
            assert_eq!(analysis.read(cx).match_id, Some(selection.match_id));
            assert_eq!(analysis.read(cx).current_game_no, Some(selection.game_no));
            assert_eq!(
                analysis.read(cx).active_checker_position_id(),
                selection.position_id
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn workspace_navigation_clicks_shortcuts_lazy_mount_and_app_reset(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let reset_gen_seen = Arc::new(AtomicU64::new(0));
        let reset_seen_clone = Arc::clone(&reset_gen_seen);

        let (window, shell) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    let entity = cx.new(|cx| AppShell::new(None, window, cx));
                    cx.subscribe(&entity, move |_, event: &AppResetEvent, _| {
                        reset_seen_clone.store(event.generation, Ordering::SeqCst);
                    })
                    .detach();
                    entity
                })
            })
            .expect("open test window");

        let analysis_entity_id = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                assert_eq!(shell.read(cx).active_view(), AppView::Home);
                assert_eq!(shell.read(cx).mounted_workspace_count(), 0);
                assert!(window.find("home-screen").visible());

                window.click("workspace-tab-analysis", cx);
                window.render_frame(cx);
                assert_eq!(
                    shell.read(cx).active_view(),
                    AppView::Workspace(WorkspaceId::Analysis)
                );
                assert_eq!(shell.read(cx).mounted_workspace_count(), 1);
                let analysis_meta = shell
                    .read(cx)
                    .workspace_mount_meta(WorkspaceId::Analysis)
                    .expect("analysis workspace lazily created");
                assert_eq!(analysis_meta.visit_count, 1);
                let analysis_id = analysis_meta.entity_id;

                for (shortcut, expected) in [
                    ("cmd-1", WorkspaceId::Play),
                    ("cmd-3", WorkspaceId::Study),
                    ("cmd-4", WorkspaceId::Positions),
                    ("cmd-5", WorkspaceId::Library),
                    ("cmd-6", WorkspaceId::Players),
                    ("cmd-7", WorkspaceId::Extras),
                ] {
                    window.press(shortcut, cx);
                    window.render_frame(cx);
                    assert_eq!(shell.read(cx).active_view(), AppView::Workspace(expected));
                }

                window.press("cmd-2", cx);
                window.render_frame(cx);
                let retained = shell
                    .read(cx)
                    .workspace_mount_meta(WorkspaceId::Analysis)
                    .expect("analysis workspace retained");
                assert_eq!(retained.entity_id, analysis_id);
                assert_eq!(retained.visit_count, 2);

                window.press("cmd-0", cx);
                window.render_frame(cx);
                assert_eq!(shell.read(cx).active_view(), AppView::Home);
                assert_eq!(shell.read(cx).mounted_workspace_count(), 7);

                analysis_id
            })
            .expect("update window for workspace navigation");

        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |s, cx| {
                s.trigger_app_reset("backup_restore", window, cx);
            });
            window.render_frame(cx);
            assert_eq!(shell.read(cx).reset_generation(), 1);
            assert_eq!(shell.read(cx).mounted_workspace_count(), 0);
            assert_eq!(shell.read(cx).active_view(), AppView::Home);

            window.press("cmd-2", cx);
            window.render_frame(cx);
            let remounted = shell
                .read(cx)
                .workspace_mount_meta(WorkspaceId::Analysis)
                .expect("fresh analysis workspace mounted");
            assert_ne!(remounted.entity_id, analysis_entity_id);
            assert_eq!(remounted.mount_generation, 1);
            assert_eq!(remounted.visit_count, 1);
        })
        .expect("update window for reset");

        assert_eq!(reset_gen_seen.load(Ordering::SeqCst), 1);
    }

    #[gpui_kit::test]
    async fn settings_opened_during_startup_waits_for_the_database(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (window, _) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                configure_app(LocalUiState::default(), false, cx);
                cx.global_mut::<DesktopAppContext>().set_connecting();
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| AppShell::new(None, window, cx))
                })
            })
            .unwrap();

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("header-settings-button", cx);
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
        })
        .unwrap();
        cx.update(|cx| cx.global_mut::<DesktopAppContext>().set_failed("offline"));
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("header-settings-button", cx);
            window.render_frame(cx);
            assert!(window.find("db-bootstrap-dialog-body").visible());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn modal_busy_lock_blocks_escape_until_cleared(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let (window, shell) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| AppShell::new(None, window, cx))
                })
            })
            .expect("open test window");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));

            window.click("header-settings-button", cx);
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(window.find("settings-modal-body").visible());

            let busy_lock = shell.read(cx).settings_modal_busy_lock();
            busy_lock.set_busy_cx(true, cx);
            window.render_frame(cx);

            window.press("escape", cx);
            window.render_frame(cx);
            assert!(
                window.has_active_dialog(cx),
                "Escape must be blocked while ModalBusyLock is active"
            );

            busy_lock.set_busy_cx(false, cx);
            window.render_frame(cx);

            window.press("escape", cx);
            window.render_frame(cx);
            assert!(
                !window.has_active_dialog(cx),
                "Escape must dismiss modal once busy lock clears"
            );
        })
        .expect("update test window for modal busy lock");
    }

    #[gpui_kit::test]
    async fn command_palette_opens_filters_and_jumps_workspaces_and_palettes(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::shell::{AppView, WorkspaceId};
        use crate::theme::NeonPaletteId;
        use gpui_kit::{Focusable, component::WindowExt};

        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let (window, shell) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| AppShell::new(None, window, cx))
                })
            })
            .expect("open test window");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(shell.read(cx).active_view(), AppView::Home);

            // Press Cmd+K to open the Command Palette
            window.press("cmd-k", cx);
            window.render_frame(cx);
            assert!(
                window.has_active_dialog(cx),
                "Cmd+K must open the Command Palette modal"
            );
            assert!(window.find("command-palette-modal").visible());

            // Filter to "players" and confirm with Enter
            let palette = shell
                .read(cx)
                .active_command_palette()
                .expect("active command palette entity")
                .clone();
            let cmd_state = palette.read(cx).command_state().clone();
            cmd_state.update(cx, |state, cx| {
                state.set_query("players", window, cx);
                state.focus(window, cx);
            });
            window.render_frame(cx);
            assert!(cmd_state.read(cx).matched_count() >= 1);

            window.press("enter", cx);
        })
        .expect("update window for command palette confirm");
        cx.run_until_parked();

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                !window.has_active_dialog(cx),
                "Confirming a Command Palette item must close the dialog"
            );
            assert_eq!(
                shell.read(cx).active_view(),
                AppView::Workspace(WorkspaceId::Players),
                "Command Palette jump must activate Players workspace"
            );

            // Re-open with Cmd+K, filter to "club", and confirm to switch appearance palette
            shell.read(cx).focus_handle(cx).focus(window, cx);
            window.press("cmd-k", cx);
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            let palette2 = shell
                .read(cx)
                .active_command_palette()
                .expect("second command palette")
                .clone();
            let cmd_state2 = palette2.read(cx).command_state().clone();
            cmd_state2.update(cx, |state, cx| {
                state.set_query("club", window, cx);
                state.focus(window, cx);
            });
            window.render_frame(cx);
            window.press("enter", cx);
        })
        .expect("update window for command palette appearance");
        cx.run_until_parked();

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                cx.global::<NeonTheme>().palette_id,
                NeonPaletteId::Club,
                "Command Palette must apply the selected appearance palette"
            );
        })
        .expect("verify command palette appearance applied");
    }

    #[gpui_kit::test]
    async fn focus_search_shortcut_focuses_active_workspace_search_input(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::shell::WorkspaceId;
        use gpui_kit::Focusable;

        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let (window, shell) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| AppShell::new(None, window, cx))
                })
            })
            .expect("open test window");

        cx.update_window(window, |_, window, cx| {
            for ws in [
                WorkspaceId::Library,
                WorkspaceId::Positions,
                WorkspaceId::Players,
                WorkspaceId::Study,
            ] {
                shell.update(cx, |s, cx| s.select_workspace(ws, window, cx));
                shell.read(cx).focus_handle(cx).focus(window, cx);
                window.render_frame(cx);
                let shell_focus = shell.read(cx).focus_handle(cx);
                assert!(shell_focus.is_focused(window));

                window.press("cmd-f", cx);
                window.render_frame(cx);
                assert!(
                    !shell_focus.is_focused(window),
                    "Cmd+F must move focus off AppShell into the {ws:?} search input"
                );
            }
        })
        .expect("update window for focus search");
    }

    #[gpui_kit::test]
    async fn switching_workspaces_focuses_workspace_handle_and_respects_empty_play_exception(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::shell::WorkspaceId;
        use gpui_kit::Focusable;
        use neondojo::play::{PlayMode, PlayPhase};

        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let (window, shell) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| AppShell::new(None, window, cx))
                })
            })
            .expect("open test window");

        cx.update_window(window, |_, window, cx| {
            let shell_focus = shell.read(cx).focus_handle(cx);

            // Switching to Analysis focuses AnalysisWorkspace without manual focus().
            shell.update(cx, |s, cx| {
                s.select_workspace(WorkspaceId::Analysis, window, cx);
            });
            window.render_frame(cx);
            let analysis = shell
                .read(cx)
                .analysis_workspace()
                .expect("analysis mounted");
            let analysis_focus = analysis.read(cx).focus_handle(cx);
            assert!(
                analysis_focus.is_focused(window),
                "switching to Analysis must focus AnalysisWorkspace"
            );
            assert!(!shell_focus.is_focused(window));

            // Switching to Study focuses StudyWorkspace without manual focus().
            shell.update(cx, |s, cx| {
                s.select_workspace(WorkspaceId::Study, window, cx);
            });
            window.render_frame(cx);
            let study = shell.read(cx).study_workspace().expect("study mounted");
            let study_focus = study.read(cx).focus_handle(cx);
            assert!(
                study_focus.is_focused(window),
                "switching to Study must focus StudyWorkspace"
            );
            assert!(!analysis_focus.is_focused(window));

            // Empty Play respects the empty-state focus exception (does not focus PlayWorkspace),
            // and restores AppShell focus instead of stranding focus on unmounted Study.
            shell.update(cx, |s, cx| {
                s.select_workspace(WorkspaceId::Play, window, cx);
            });
            window.render_frame(cx);
            let play = shell.read(cx).play_workspace().expect("play mounted");
            let play_focus = play.read(cx).focus_handle(cx);
            assert!(
                !play_focus.is_focused(window),
                "empty Play must not steal focus onto PlayWorkspace"
            );
            assert!(
                shell_focus.is_focused(window),
                "leaving focused Study for empty Play must not strand focus on unmounted Study"
            );

            // Once Play has an active session, switching back to Play focuses PlayWorkspace.
            let session = crate::workspaces::play::tests::make_session(
                PlayPhase::Move,
                PlayMode::Competition,
            );
            let session_entity = play.read(cx).session_entity().clone();
            session_entity.update(cx, |se, cx| se.set_session_for_test(session, false, cx));

            shell.update(cx, |s, cx| {
                s.select_workspace(WorkspaceId::Library, window, cx);
                s.select_workspace(WorkspaceId::Play, window, cx);
            });
            window.render_frame(cx);
            assert!(
                play_focus.is_focused(window),
                "switching to Play with an active session must focus PlayWorkspace"
            );
        })
        .expect("verify workspace focus transitions");
    }

    #[gpui_kit::test]
    async fn clicking_action_button_in_workspace_keeps_focus_on_workspace_handle(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::shell::WorkspaceId;
        use gpui_kit::Focusable;

        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let (window, shell) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| AppShell::new(None, window, cx))
                })
            })
            .expect("open root test window");

        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |s, cx| {
                s.select_workspace(WorkspaceId::Study, window, cx);
            });
            window.render_frame(cx);

            let shell_focus = shell.read(cx).focus_handle(cx);
            let study = shell.read(cx).study_workspace().expect("study mounted");
            let study_focus = study.read(cx).focus_handle(cx);
            assert!(study_focus.is_focused(window));

            // Mouse-clicking an ActionButton inside Study must keep focus on StudyWorkspace,
            // not yank it back up to AppShell.
            window.click("study-overview-refresh", cx);
            window.render_frame(cx);
            assert!(
                study_focus.is_focused(window),
                "ActionButton click inside Study must keep focus on StudyWorkspace"
            );
            assert!(
                !shell_focus.is_focused(window),
                "ActionButton click must not yank focus back to AppShell"
            );
        })
        .expect("verify ActionButton click preserves workspace focus");
    }

    #[gpui_kit::test]
    async fn app_shell_forwards_analysis_menu_actions_when_shell_holds_focus(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::keybindings::{AnalyzeGame, CopyPositionId, NextPosition, PrevPosition};
        use crate::shell::WorkspaceId;
        use crate::workspaces::analysis::state::ActiveBoardTarget;
        use gpui_kit::Focusable;
        use neondojo::model::Position;
        use neondojo_rules::backgammon::initial_board;
        use uuid::Uuid;

        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let (window, shell) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| AppShell::new(None, window, cx))
                })
            })
            .expect("open test window");

        let match_id = Uuid::new_v4();
        let pos1_id = Uuid::new_v4();
        let pos2_id = Uuid::new_v4();

        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |s, cx| {
                s.select_workspace(WorkspaceId::Analysis, window, cx);
            });
            window.render_frame(cx);

            let pos1 = Position {
                cube_enabled: Some(true),
                id: pos1_id,
                match_uuid: match_id,
                ordinal: 1,
                game_no: 1,
                ply: 1,
                player: 0,
                dice: vec![3, 1],
                board: initial_board().to_vec(),
                position_id: "4HPwATDgc/ABMA".to_string(),
                gnubg_match_id: "cInlAAAAAAAE".to_string(),
                notation: "8/5 6/5".to_string(),
            };
            let pos2 = Position {
                cube_enabled: Some(true),
                id: pos2_id,
                match_uuid: match_id,
                ordinal: 2,
                game_no: 1,
                ply: 2,
                player: 1,
                dice: vec![6, 5],
                board: initial_board().to_vec(),
                position_id: "4HPwATDgc/ABMB".to_string(),
                gnubg_match_id: "cInlAAAAAAAE".to_string(),
                notation: "24/13".to_string(),
            };

            let analysis = shell
                .read(cx)
                .analysis_workspace()
                .expect("analysis mounted");
            analysis.update(cx, |ws, cx| {
                ws.match_id = Some(match_id);
                ws.welcome_mode = false;
                ws.current_game_no = Some(1);
                ws.positions = vec![pos1, pos2];
                ws.active_target = Some(ActiveBoardTarget::Checker {
                    position_id: pos1_id,
                });
                cx.notify();
            });
            window.render_frame(cx);

            // Force focus onto AppShell (simulating macOS menu bar dispatch while shell has focus).
            let shell_focus = shell.read(cx).focus_handle(cx);
            shell_focus.focus(window, cx);
            window.render_frame(cx);
            assert!(shell_focus.is_focused(window));

            // NextPosition advances Analysis from pos1 to pos2 even while AppShell is focused.
            window.dispatch_action(Box::new(NextPosition), cx);
        })
        .expect("dispatch NextPosition while AppShell holds focus");
        cx.run_until_parked();

        cx.update_window(window, |_, window, cx| {
            let analysis = shell
                .read(cx)
                .analysis_workspace()
                .expect("analysis mounted");
            window.render_frame(cx);
            assert_eq!(
                analysis.read(cx).active_checker_position_id(),
                Some(pos2_id),
                "NextPosition dispatched while AppShell holds focus must advance Analysis"
            );

            // CopyPositionId copies pos2's position ID even while AppShell is focused.
            window.dispatch_action(Box::new(CopyPositionId), cx);
        })
        .expect("dispatch CopyPositionId while AppShell holds focus");
        cx.run_until_parked();

        cx.update_window(window, |_, window, cx| {
            let analysis = shell
                .read(cx)
                .analysis_workspace()
                .expect("analysis mounted");
            window.render_frame(cx);
            assert!(
                analysis.read(cx).copied_feedback,
                "CopyPositionId dispatched while AppShell holds focus must run on Analysis"
            );
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("4HPwATDgc/ABMB")
            );

            // AnalyzeGame forwards cleanly to Analysis without panicking.
            window.dispatch_action(Box::new(AnalyzeGame), cx);
        })
        .expect("dispatch AnalyzeGame while AppShell holds focus");
        cx.run_until_parked();

        cx.update_window(window, |_, window, cx| {
            // When another workspace is active, AppShell must NOT forward Analysis actions.
            shell.update(cx, |s, cx| {
                s.select_workspace(WorkspaceId::Library, window, cx);
            });
            let shell_focus = shell.read(cx).focus_handle(cx);
            shell_focus.focus(window, cx);
            window.render_frame(cx);
            window.dispatch_action(Box::new(PrevPosition), cx);
        })
        .expect("dispatch PrevPosition while Library is active");
        cx.run_until_parked();

        cx.update_window(window, |_, window, cx| {
            let analysis = shell
                .read(cx)
                .analysis_workspace()
                .expect("analysis mounted");
            window.render_frame(cx);
            assert_eq!(
                analysis.read(cx).active_checker_position_id(),
                Some(pos2_id),
                "Analysis menu actions must not fire while another workspace is active"
            );
        })
        .expect("verify AppShell forwards Analysis menu actions");
    }

    #[gpui_kit::test]
    async fn settings_dialog_supports_all_categories_scoped_preview_draft_guard_and_live_i18n(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let dir = tempdir().expect("temp dir");
        let state_path = dir.path().join("ui-state.json");

        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let persist_for_shell = state_path.clone();
        let (window, shell) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                    cx.new(|cx| AppShell::new(Some(persist_for_shell), window, cx))
                })
            })
            .expect("open test window");

        cx.update_window(window, |_, window, cx| {
            // Seed a re-translatable AppError notice to prove live EN -> DE updates.
            shell.update(cx, |s, cx| {
                s.push_notice(
                    AppNotice {
                        id: "i18n-err".into(),
                        kind: BannerKind::Error,
                        title: None,
                        message: AppError::with_params(
                            "app",
                            "error.request",
                            [("status", 503.into())],
                        )
                        .into(),
                        dismissible: true,
                    },
                    cx,
                );
            });
            window.render_frame(cx);
            assert_eq!(current_locale(cx), Locale::En);

            // Open Settings via Cmd+,
            window.press("cmd-,", cx);
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));

            assert_eq!(
                window.find("settings-my-profile").label(),
                Some("My player profile")
            );

            // Select German in General (must NOT mutate live locale until Apply)
            let language = "settings-locale-group";
            assert_eq!(
                window.within(language).find_by_label("English").checked(),
                Some(true)
            );
            window.within(language).click(0usize, cx);
            window.render_frame(cx);
            assert_eq!(current_locale(cx), Locale::En);

            assert_eq!(
                window.within(language).find_by_label("Deutsch").checked(),
                Some(true)
            );

            // Switch to Appearance: choose Club + Dark -> scoped preview stays isolated until Apply
            window.click("settings-cat-appearance", cx);
            window.render_frame(cx);
            assert!(window.find("settings-ui-appearance-preview").visible());
            let palette = "settings-palette-group";
            let mode = "settings-display-mode-group";
            assert_eq!(
                window.within(palette).find_by_label("Graphite").checked(),
                Some(true)
            );
            assert_eq!(
                window.within(mode).find_by_label("System").checked(),
                Some(true)
            );
            window.within(palette).click(1usize, cx);
            window.within(mode).click(1usize, cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(palette).find_by_label("Club").checked(),
                Some(true)
            );
            assert_eq!(
                window.within(mode).find_by_label("Dark").checked(),
                Some(true)
            );
            assert_eq!(NeonTheme::current_palette(cx).id, NeonPaletteId::Graphite);

            // Visit Board (renders pinned BoardView + 3 artwork pickers alongside scrollable gallery)
            window.click("settings-cat-board", cx);
            window.render_frame(cx);
            assert!(window.find("board-gallery-forest").visible());
            assert!(window.find("settings-board-preview-pane").visible());
            assert!(window.find("settings-picker-checkers").visible());
            assert!(window.find("settings-picker-cube").visible());
            assert!(window.find("settings-picker-dice").visible());
            window.click("settings-picker-dice", cx);
            window.render_frame(cx);
            assert_eq!(window.find("settings-picker-dice").expanded(), Some(true));
            window.press("down", cx);
            window.press("enter", cx);
            window.render_frame(cx);
            assert!(window.find("settings-board-preview-pane").visible());

            window.click("settings-cat-analysis", cx);
            window.render_frame(cx);

            // Escape and the header close button preserve dirty drafts as well.
            window.press("escape", cx);
            window.render_frame(cx);
            assert!(window.find("settings-draft-guard-body").visible());
            window.click("draft-guard-keep", cx);
            window.render_frame(cx);
            let close_id = gpui_kit::test::TestQueryExt::find_all_by_label(window, "Close")
                .into_iter()
                .find(|el| format!("{:?}", el.path().last()).contains("modal-close-button"))
                .expect("modal header close button")
                .path()
                .last()
                .unwrap()
                .clone();
            window.click(close_id, cx);
            window.render_frame(cx);
            assert!(window.find("settings-draft-guard-body").visible());

            // Click Apply & Continue inside the draft guard -> applies live DE + Club Dark and closes!
            window.click("draft-guard-apply", cx);
            window.render_frame(cx);

            assert!(!window.has_active_dialog(cx));
            assert_eq!(current_locale(cx), Locale::De);
            let active = NeonTheme::current_palette(cx);
            assert_eq!(active.id, NeonPaletteId::Club);
            assert_eq!(active.mode, ResolvedMode::Dark);

            // Verify live re-translation of AppError notice & workspace labels
            assert_eq!(
                shell.read(cx).notices()[0].message.resolve(cx).as_ref(),
                "Anfrage fehlgeschlagen (HTTP 503)."
            );
            assert_eq!(WorkspaceId::Play.localized_label(Locale::De), "Spielen");

            shell.update(cx, |s, cx| {
                s.open_settings_modal_at(SettingsCategory::Play, window, cx);
            });
            for (locale, left, right) in [
                (Locale::De, "← Links", "Rechts →"),
                (Locale::En, "← Left", "Right →"),
            ] {
                set_locale(locale, cx);
                window.render_frame(cx);
                assert_eq!(
                    window
                        .within("settings-bearoff-direction-group")
                        .find(0usize)
                        .label(),
                    Some(left)
                );
                assert_eq!(
                    window
                        .within("settings-bearoff-direction-group")
                        .find(1usize)
                        .label(),
                    Some(right)
                );
            }
            window.click("settings-cat-general", cx);
            set_locale(Locale::De, cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("settings-my-profile").label(),
                Some("Mein Spielerprofil")
            );
            LocalUiState::flush_pending_saves();
            assert_eq!(LocalUiState::load_or_default(&state_path).locale, "de");
            window.within("settings-locale-group").click(1usize, cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("settings-modal-apply").label(),
                Some("Anwenden")
            );
            window.click("settings-modal-apply", cx);
            window.render_frame(cx);
            assert_eq!(current_locale(cx), Locale::En);
            assert_eq!(
                window.find("settings-my-profile").label(),
                Some("My player profile")
            );
            assert_eq!(
                shell.read(cx).notices()[0].message.resolve(cx).as_ref(),
                "Request failed (HTTP 503)."
            );
            window.click("settings-modal-done", cx);

            // Open Settings directly at Profiles category
            shell.update(cx, |s, cx| {
                s.open_settings_modal_at(SettingsCategory::Profiles, window, cx);
            });
            window.render_frame(cx);
            assert_eq!(
                shell
                    .read(cx)
                    .active_settings_view()
                    .unwrap()
                    .read(cx)
                    .category(),
                SettingsCategory::Profiles
            );
        })
        .expect("update window for full settings lifecycle");

        LocalUiState::flush_pending_saves();
        let reloaded = LocalUiState::load_or_default(&state_path);
        assert_eq!(reloaded.locale, "en");
        assert_eq!(reloaded.appearance.theme, NeonPaletteId::Club);
        assert_eq!(reloaded.appearance.mode, ThemeMode::Dark);
    }

    struct ReviewShowcase {
        mode: BoardViewMode,
    }
    impl Render for ReviewShowcase {
        fn render(
            &mut self,
            _window: &mut gpui_kit::Window,
            cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let explanation =
                explain_checker_plays(initial_board(), 0, [3, 1], "8/5 6/5", "13/10 24/23")
                    .expect("explain opening 3-1");

            let view = cx.entity();
            div()
                .v_flex()
                .gap(px(12.0))
                .p(px(16.0))
                .child(
                    PreviewBoardControls::new("review-preview-controls", self.mode)
                        .on_mode(move |mode, _, cx| {
                            view.update(cx, |view, cx| {
                                view.mode = mode;
                                cx.notify();
                            });
                        })
                        .preview_summary("White", "8/5 6/5")
                        .can_reset(true),
                )
                .child(
                    MoveHistoryRow::new("review-row-1", "1", 0, "Alice", "8/5 6/5")
                        .dice(vec![3, 1])
                        .board_i32(&initial_board())
                        .assessment(Some(MoveAssessmentBadge {
                            equity_loss: 0.085,
                            severity: MoveSeverity::Blunder,
                            source: AssessmentSource::Engine,
                            engine: "NeonGammon".into(),
                            depth: Some("3-ply".into()),
                        }))
                        .selected(true),
                )
                .child(
                    CubeDecisionDetailsView::new(
                        "review-cube-details",
                        0,
                        false,
                        ["Alice".into(), "Bob".into()],
                    )
                    .match_id("MAAAAAAAAAAA")
                    .evaluation(Some(CubeEvaluationData {
                        no_double: 1.12,
                        double_take: 1.24,
                        double_pass: 1.0,
                        unit: CubeEquityUnit::NormalizedCubeful,
                        probabilities: Some([0.78, 0.36, 0.04, 0.22, 0.03, 0.002]),
                    })),
                )
                .child(
                    MoveExplanationView::from_explanation(
                        "review-move-explanation",
                        "8/5 6/5",
                        "13/10 24/23",
                        &explanation,
                        None,
                        None,
                    )
                    .show_glossary(true),
                )
        }
    }

    #[gpui_kit::test]
    async fn shared_review_foundation_renders_cleanly_in_headless_gpui(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let (window, _view) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                    cx.new(|_| ReviewShowcase {
                        mode: BoardViewMode::Arrows,
                    })
                })
            })
            .expect("open review showcase window");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("review-preview-controls").visible());
            let modes = "preview-mode-nav";
            assert_eq!(
                window.within(modes).find_by_label("Arrows").checked(),
                Some(true)
            );
            for (index, label) in [(0usize, "Initial"), (2, "Final"), (1, "Arrows")] {
                window.within(modes).click(index, cx);
                window.render_frame(cx);
                assert_eq!(
                    window.within(modes).find_by_label(label).checked(),
                    Some(true)
                );
                assert!(
                    window
                        .find("preview-summary")
                        .label()
                        .unwrap()
                        .contains(label)
                );
            }
            window.focus_next(cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(modes).find_by_label("Initial").focused(),
                Some(true)
            );
            for (key, label) in [
                ("right", "Arrows"),
                ("right", "Final"),
                ("right", "Initial"),
                ("end", "Final"),
                ("home", "Initial"),
                ("left", "Final"),
            ] {
                window.press(key, cx);
                window.render_frame(cx);
                assert_eq!(
                    window.within(modes).find_by_label(label).checked(),
                    Some(true),
                    "{key} selects {label}"
                );
            }
            assert!(window.find("review-row-1").visible());
            assert!(window.find("review-cube-details").visible());
            assert!(window.find("cube-too-good-callout").visible());
            assert!(window.find("cube-chances-table").visible());
            assert!(window.find("cube-take-point").visible());
            assert!(window.find("review-move-explanation").visible());
        })
        .expect("render review showcase");
    }

    #[gpui_kit::test]
    async fn tokio_bridge_aborts_dropped_reads_but_preserves_dropped_writes(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            TokioBridge::init(cx).expect("init tokio bridge");
        });

        let read_completed = Arc::new(AtomicBool::new(false));
        let read_flag = Arc::clone(&read_completed);
        let read_task = cx.update(|cx| {
            TokioBridge::spawn_read(cx, async move {
                tokio::time::sleep(Duration::from_millis(200)).await;
                read_flag.store(true, Ordering::SeqCst);
            })
        });
        drop(read_task);

        let write_completed = Arc::new(AtomicBool::new(false));
        let write_flag = Arc::clone(&write_completed);
        let write_task = cx.update(|cx| {
            TokioBridge::spawn_write(cx, async move {
                tokio::time::sleep(Duration::from_millis(30)).await;
                write_flag.store(true, Ordering::SeqCst);
            })
        });
        drop(write_task);

        std::thread::sleep(Duration::from_millis(260));
        assert!(
            !read_completed.load(Ordering::SeqCst),
            "dropped read task must be aborted"
        );
        assert!(
            write_completed.load(Ordering::SeqCst),
            "dropped write task must complete"
        );
    }

    #[gpui_kit::test]
    async fn dropping_a_started_facade_read_drops_its_future_and_writes_finish(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use std::sync::mpsc;
        let deadline = Duration::from_secs(3);
        cx.update(|cx| TokioBridge::init(cx).unwrap());
        let (started, start) = mpsc::channel();
        let (alive, finished) = mpsc::channel::<()>();
        let read = cx.update(|cx| {
            TokioBridge::read(cx, move || async move {
                let guard = alive;
                started.send(()).unwrap();
                std::future::pending::<()>().await;
                drop(guard);
            })
        });
        start.recv_timeout(deadline).unwrap();
        drop(read);
        assert_eq!(
            finished.recv_timeout(deadline),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );

        let (release, released) = tokio::sync::oneshot::channel();
        let (committed, completion) = mpsc::channel();
        let write = cx.update(|cx| {
            TokioBridge::write(cx, move || async move {
                released.await.unwrap();
                committed.send(()).unwrap();
            })
        });
        drop(write);
        release.send(()).unwrap();
        completion.recv_timeout(deadline).unwrap();
    }

    #[gpui_kit::test]
    async fn cross_workspace_events_route_end_to_end_through_app_shell(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::events::WorkspaceEvent;
        use crate::workspaces::extras::ExtrasTool;
        use crate::workspaces::study::common::StudyTab;
        use uuid::Uuid;

        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let (window, shell) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| AppShell::new(None, window, cx))
                })
            })
            .expect("open shell test window");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let match_id = Uuid::new_v4();
            let session_id = Uuid::new_v4();

            // OpenMatchInAnalysis routes to Analysis and records open match state
            shell.update(cx, |s, cx| {
                s.handle_workspace_event(
                    WorkspaceEvent::OpenMatchInAnalysis {
                        match_id,
                        game_no: Some(2),
                        position_id: None,
                        decision_no: None,
                    },
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert_eq!(
                shell.read(cx).active_view(),
                AppView::Workspace(WorkspaceId::Analysis)
            );
            assert!(shell.read(cx).has_open_match());

            // OpenPlaySession routes to Play
            shell.update(cx, |s, cx| {
                s.handle_workspace_event(
                    WorkspaceEvent::OpenPlaySession {
                        session_id,
                        resume: true,
                    },
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert_eq!(
                shell.read(cx).active_view(),
                AppView::Workspace(WorkspaceId::Play)
            );

            // SearchPositionInLibrary routes to Library
            shell.update(cx, |s, cx| {
                s.handle_workspace_event(
                    WorkspaceEvent::SearchPositionInLibrary {
                        position_id: "4HPwATDgc/ABMA".into(),
                    },
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert_eq!(
                shell.read(cx).active_view(),
                AppView::Workspace(WorkspaceId::Library)
            );

            // OpenExtrasTool normalizes "matches" -> Duels and "backup" -> Backup
            shell.update(cx, |s, cx| {
                s.handle_workspace_event(
                    WorkspaceEvent::OpenExtrasTool {
                        tool: "backup".into(),
                    },
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert_eq!(
                shell.read(cx).active_view(),
                AppView::Workspace(WorkspaceId::Extras)
            );
            let extras = shell.read(cx).extras_workspace().expect("extras mounted");
            assert_eq!(extras.read(cx).active_tool(), ExtrasTool::Backup);

            // OpenStudyReport routes to Study -> Reports tab
            shell.update(cx, |s, cx| {
                s.handle_workspace_event(WorkspaceEvent::OpenStudyReport { match_id }, window, cx);
            });
            window.render_frame(cx);
            assert_eq!(
                shell.read(cx).active_view(),
                AppView::Workspace(WorkspaceId::Study)
            );
            let study = shell.read(cx).study_workspace().expect("study mounted");
            assert_eq!(study.read(cx).active_tab(), StudyTab::Reports);

            // SetBenchmarkBusy toggles the global benchmark banner
            shell.update(cx, |s, cx| {
                s.handle_workspace_event(WorkspaceEvent::SetBenchmarkBusy(true), window, cx);
            });
            window.render_frame(cx);
            assert!(shell.read(cx).is_benchmark_busy());
            assert!(window.find("global-benchmark-busy-banner").visible());

            // OpenSettings opens Settings at the requested category
            shell.update(cx, |s, cx| {
                s.handle_workspace_event(
                    WorkspaceEvent::OpenSettings {
                        category: SettingsCategory::Play,
                    },
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert_eq!(
                shell
                    .read(cx)
                    .active_settings_view()
                    .expect("settings open")
                    .read(cx)
                    .category(),
                SettingsCategory::Play
            );
            window.close_dialog(cx);
            window.render_frame(cx);

            // TriggerAppReset tears down every mounted workspace and clears open match
            shell.update(cx, |s, cx| {
                s.handle_workspace_event(
                    WorkspaceEvent::TriggerAppReset {
                        reason: "backup_restore".into(),
                    },
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert_eq!(shell.read(cx).mounted_workspace_count(), 0);
            assert_eq!(shell.read(cx).active_view(), AppView::Home);
            assert!(!shell.read(cx).has_open_match());
            assert_eq!(shell.read(cx).reset_generation(), 1);
        })
        .expect("route cross-workspace events");
    }

    pub(super) fn supported_desktop_viewports() -> Vec<(f32, f32)> {
        serde_json::from_str(include_str!(
            "../../../tests/fixtures/desktop-viewports.json"
        ))
        .expect("desktop viewport width and height pairs")
    }

    #[test]
    fn supported_desktop_viewports_open_a_centered_window_within_the_usable_display() {
        for (width, height) in supported_desktop_viewports()
            .into_iter()
            .chain([(1280., 800.)])
        {
            // A second display can have a negative origin; the Dock and menu bar take space.
            let usable = Bounds::new(
                gpui_kit::point(px(-width), px(28.)),
                size(px(width), px(height - 96.)),
            );
            let window = initial_window_bounds(usable);
            assert_eq!(window.center(), usable.center());
            assert!(
                window.size.width <= usable.size.width && window.size.height <= usable.size.height
            );
            assert!(
                window.size.width >= usable.size.width * 0.84
                    && window.size.height >= usable.size.height * 0.84
            );
        }
    }

    #[gpui_kit::test]
    async fn supported_desktop_viewports_render_all_workspaces_without_overflow_or_overlap(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::point;

        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        for (width, height) in supported_desktop_viewports() {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.0), px(0.0)),
                    size(px(width), px(height)),
                ))),
                ..WindowOptions::default()
            };

            let (window, shell) = cx
                .update(|cx| {
                    gpui_kit::open_window(options, cx, |window, cx| {
                        cx.new(|cx| AppShell::new(None, window, cx))
                    })
                })
                .expect("open Tier-1 desktop viewport window");

            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let tol = px(1.5);

                // Verify Home screen geometry
                let header = window.find("app-header");
                let home = window.find("home-screen");
                let footer = window.find("app-footer");
                assert!(header.visible(), "{width}x{height}: header visible");
                assert!(home.visible(), "{width}x{height}: home visible");
                assert!(footer.visible(), "{width}x{height}: footer visible");
                assert!(
                    header.bounds().right() <= px(width) + tol,
                    "{width}x{height}: header overflows right ({:?})",
                    header.bounds()
                );
                assert!(
                    header.bounds().bottom() <= home.bounds().top() + tol,
                    "{width}x{height}: header overlaps home"
                );
                assert!(
                    home.bounds().bottom() <= footer.bounds().top() + tol,
                    "{width}x{height}: home overlaps footer"
                );
                assert!(
                    footer.bounds().bottom() <= px(height) + tol,
                    "{width}x{height}: footer overflows viewport ({:?})",
                    footer.bounds()
                );

                // Verify all 7 real GPUI workspaces fit cleanly with zero overlap or overflow
                for &ws in WorkspaceId::ALL {
                    shell.update(cx, |s, cx| s.select_workspace(ws, window, cx));
                    window.render_frame(cx);

                    let panel_id = format!("workspace-panel-{}", ws.id());
                    let h = window.find("app-header");
                    let panel = window.find(gpui_kit::SharedString::from(panel_id.clone()));
                    let f = window.find("app-footer");

                    assert!(
                        panel.visible(),
                        "{width}x{height}: {panel_id} must be visible"
                    );
                    assert!(
                        panel.bounds().size.width >= px(width * 0.9),
                        "{width}x{height}: {panel_id} width too narrow ({:?})",
                        panel.bounds()
                    );
                    assert!(
                        panel.bounds().size.height >= px(height * 0.6),
                        "{width}x{height}: {panel_id} height too short ({:?})",
                        panel.bounds()
                    );
                    assert!(
                        panel.bounds().right() <= px(width) + tol,
                        "{width}x{height}: {panel_id} overflows right ({:?})",
                        panel.bounds()
                    );
                    assert!(
                        h.bounds().bottom() <= panel.bounds().top() + tol,
                        "{width}x{height}: header overlaps {panel_id}"
                    );
                    assert!(
                        panel.bounds().bottom() <= f.bounds().top() + tol,
                        "{width}x{height}: {panel_id} overlaps footer"
                    );
                    assert!(
                        f.bounds().bottom() <= px(height) + tol,
                        "{width}x{height}: footer overflows viewport on {panel_id}"
                    );
                }

                // Verify Settings modal fits inside every Tier-1 desktop viewport
                shell.update(cx, |s, cx| s.open_settings_modal(window, cx));
                window.render_frame(cx);
                let modal = window.find("settings-modal-body");
                assert!(modal.visible(), "{width}x{height}: settings modal visible");
                assert!(
                    modal.bounds().right() <= px(width) + tol
                        && modal.bounds().bottom() <= px(height) + tol,
                    "{width}x{height}: settings modal overflows viewport ({:?})",
                    modal.bounds()
                );
                window.close_dialog(cx);
                window.render_frame(cx);
            })
            .expect("verify Tier-1 desktop layout bounds");
        }
    }

    #[gpui_kit::test]
    async fn german_draft_guard_buttons_stay_within_dialog_bounds(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (window, _) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                configure_app(
                    LocalUiState {
                        locale: "de".into(),
                        ..LocalUiState::default()
                    },
                    false,
                    cx,
                );
                gpui_kit::open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.0), px(0.0)),
                            size(px(1280.0), px(800.0)),
                        ))),
                        ..WindowOptions::default()
                    },
                    cx,
                    |window, cx| cx.new(|cx| AppShell::new(None, window, cx)),
                )
            })
            .expect("open German draft guard window");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.press("cmd-,", cx);
            window.render_frame(cx);
            // Switch language to dirty the draft, then press Escape to open the guard.
            window.within("settings-locale-group").click(1usize, cx);
            window.render_frame(cx);
            window.press("escape", cx);
            window.render_frame(cx);

            let guard_body = window.find("settings-draft-guard-body");
            assert!(guard_body.visible());
            let max_right = guard_body.bounds().right() + px(2.0);
            for btn_id in [
                "draft-guard-keep",
                "draft-guard-discard",
                "draft-guard-apply",
            ] {
                let btn = window.find(btn_id);
                assert!(btn.visible(), "{btn_id} must be visible in German");
                assert!(
                    btn.bounds().right() <= max_right,
                    "DE {btn_id} ({:?}) overflows draft guard body right ({:?})",
                    btn.bounds(),
                    guard_body.bounds()
                );
            }
        })
        .expect("verify German draft guard layout");
    }

    #[test]
    fn all_literal_i18n_keys_in_desktop_exist_in_catalog() {
        use neondojo_i18n::I18n;

        let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut missing = Vec::new();
        let mut checked = 0usize;

        for entry in walkdir::WalkDir::new(&src_dir)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("rs"))
        {
            let content = std::fs::read_to_string(entry.path()).expect("read source file");
            // Strip test modules so intentional negative-lookup tests don't trigger false positives.
            let scan = content.split("#[cfg(test)]").next().unwrap_or(&content);
            let rel = entry
                .path()
                .strip_prefix(&src_dir)
                .unwrap_or(entry.path())
                .display()
                .to_string();

            for marker in [
                "I18n::t(",
                "I18n::format(",
                "UiText::localized(",
                "crate::i18n::t(",
            ] {
                let mut offset = 0usize;
                while let Some(pos) = scan[offset..].find(marker) {
                    let start = offset + pos + marker.len();
                    offset = start;
                    let Some(args) = extract_balanced_paren_args(&scan[start..]) else {
                        continue;
                    };
                    let parts = split_top_level_args(args);
                    let (group_idx, key_idx) = if marker == "UiText::localized(" {
                        (0, 1)
                    } else {
                        (1, 2)
                    };
                    let Some(group) = parts.get(group_idx).and_then(|s| parse_string_literal(s))
                    else {
                        continue;
                    };
                    let Some(key) = parts.get(key_idx).and_then(|s| parse_string_literal(s)) else {
                        continue;
                    };
                    checked += 1;
                    if I18n::try_t(Locale::En, &group, &key).is_none() {
                        missing.push(format!("{rel}: ({group:?}, {key:?})"));
                    }
                }
            }
        }

        assert!(
            checked > 200,
            "expected >200 i18n calls checked, got {checked}"
        );
        assert!(
            missing.is_empty(),
            "missing i18n catalog keys in crates/neondojo-desktop/src:\n{}",
            missing.join("\n")
        );
    }

    fn extract_balanced_paren_args(input: &str) -> Option<&str> {
        let mut depth = 0usize;
        let mut in_str = false;
        let mut escaped = false;
        for (idx, ch) in input.char_indices() {
            if in_str {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_str = false;
                }
                continue;
            }
            match ch {
                '"' => in_str = true,
                '(' => depth += 1,
                ')' => {
                    if depth == 0 {
                        return Some(&input[..idx]);
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
        None
    }

    fn split_top_level_args(args: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut depth = 0usize;
        let mut in_str = false;
        let mut escaped = false;
        let mut start = 0usize;
        for (idx, ch) in args.char_indices() {
            if in_str {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_str = false;
                }
                continue;
            }
            match ch {
                '"' => in_str = true,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    out.push(args[start..idx].trim());
                    start = idx + 1;
                }
                _ => {}
            }
        }
        if start <= args.len() {
            out.push(args[start..].trim());
        }
        out
    }

    fn parse_string_literal(token: &str) -> Option<String> {
        let trimmed = token.trim();
        let inner = trimmed.strip_prefix('"')?.strip_suffix('"')?;
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                out.push(chars.next()?);
            } else if ch == '"' {
                return None;
            } else {
                out.push(ch);
            }
        }
        Some(out)
    }
}
