//! NeonDojo top-level GPUI desktop application shell (`AppShell`).
//!
//! Layout and shell responsibilities:
//! - Single-row header: brand mark -> Home, 7 workspace tabs in canonical order,
//!   Help dropdown (`NeonDojo manual`, `NeonGammon manual`), `ProfileSelector`,
//!   and compact Settings gear button (`Cmd+,`).
//! - Finder-safe async backend startup (`CoreRuntime::start`) with native
//!   Library open failure and retry banner/dialog (never panics).
//! - Live `neondojo-i18n` localization across header, menus, home, footer, and
//!   re-translatable `AppNotice` / `AppError` banners.
//! - Complete Settings & Profiles dialog (`src/settings/`) with 3-destination
//!   dirty tracking and `SettingsDraftGuardDialog`.
//! - Lazy `Option<Entity<...Workspace>>` workspace instances preserving state
//!   across tab switches, full [`crate::events::WorkspaceEvent`] cross-workspace
//!   routing, plus an `AppResetEvent` hook for backup restores.

use crate::app_context::{
    BackendConnectionState, DesktopAppContext, library_error_message, shutdown_core_runtime,
};
use crate::command_palette::{CommandPaletteView, PaletteCommand, open_command_palette_dialog};
use crate::diagnostics::{
    DiagnosticEngines, DiagnosticsSnapshot, EngineDiagnostics, record_domain_error,
};
use crate::events::{PlayersTab, WorkspaceEvent};
use crate::exit_guard::{self, ExitIntent, RecoveredNotesChoice, UnsavedNotesChoice};
use crate::i18n::{LocaleGlobal, current_locale};
use crate::keybindings::{
    AnalyzeGame, AnalyzeMatch, CTX_APP, CloseWindow, CopyPositionId, ExportCurrentMatch,
    FocusSearch, GoHome, ImportMatchFiles, ImportMatchFolder, LibraryDismiss,
    LibraryOpenFocusedMatch, LibraryRefresh, LibraryRowNext, LibraryRowPrev, LibrarySelectPage,
    LibraryToggleInspector, LibraryToggleRowSelection, ManageProfiles, MenuState, NewPlayMatch,
    NextError, NextPosition, OpenAbout, OpenCommandPalette, OpenDatabaseBackup, OpenDiagnostics,
    OpenLibraryFile, OpenNeonGammonManual, OpenSettings, OpenUserGuide, PlayersNavigateBack,
    PlayersNavigateForward, PlayersRefresh, PlayersTabInsights, PlayersTabProfile, PlayersTabStats,
    PositionsNewPosition, PositionsRefresh, PositionsTabDecisions, PositionsTabSaved,
    PositionsTabSimilar, PositionsToggleBookmark, PrevError, PrevPosition, ResetPaneWidths,
    RolloutChecker, RolloutCube, SelectWorkspaceAnalysis, SelectWorkspaceExtras,
    SelectWorkspaceLibrary, SelectWorkspacePlay, SelectWorkspacePlayers, SelectWorkspacePositions,
    SelectWorkspaceStudy, SetModeDark, SetModeLight, SetModeSystem, SetPaletteClub,
    SetPaletteGraphite, SetPaletteLeonie, SetPaletteOcean, SetPalettePaper, ShowProfileChanges,
    ToggleDiceEquity, install_app_menus,
};
use crate::local_state::LocalUiState;
use crate::settings::draft_guard::SettingsCategory;
use crate::settings::{
    AppliedSettingsEvent, EngineSettingsUpdated, SavedPlayDefaults, SettingsDialogView,
    open_settings_dialog,
};
use crate::startup_profile::{
    FacadeStartupProfileService, StartupProfilePickerView, StartupProfileService,
    open_startup_profile_dialog,
};
use crate::theme::{
    NeonPalette, NeonPaletteId, NeonTheme, NeonTypographyExt, ResolvedMode, ThemeMode,
};
use crate::tokio_bridge::TokioBridge;
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, EngineHealth, EngineStatusDot, StatusBanner};
use crate::ui::drop_zone::{DroppedMatchBatch, MatchDropZone};
use crate::ui::icons::{ActionIconName, brand_logo};
use crate::ui::modal::{ModalBusyLock, ModalConfig, ModalSize, has_busy_modal, open_modal_dialog};
use crate::ui::text_nav::{TextNavBar, TextNavDensity, TextNavItem};
use crate::workspaces::analysis::AnalysisWorkspace;
use crate::workspaces::extras::ExtrasWorkspace;
use crate::workspaces::extras::versions::listed_engine_diagnostics;
use crate::workspaces::library::LibraryWorkspace;
use crate::workspaces::play::PlayWorkspace;
use crate::workspaces::players::PlayersWorkspace;
use crate::workspaces::positions::{PositionsSubView, PositionsWorkspace};
use crate::workspaces::study::StudyWorkspace;
use gpui_kit::{
    Anchor, AnyElement, App, AppContext, BorrowAppContext, ClipboardItem, Context, Entity,
    EntityId, EventEmitter, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, PathPromptOptions, Render, SharedString, StyleRefinement, Styled,
    Task, TestSupportExt, WeakEntity, Window, base::StyledExt, component::WindowExt,
    component::popover::Popover, component::status_bar::StatusBar, div, prelude::FluentBuilder, px,
};
use neondojo::api::{VersionInfo, version_info};
use neondojo::runtime::CoreRuntime;
use neondojo_i18n::{I18n, Locale, Param};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;

/// Copyright line displayed in NeonDojo's About dialog and macOS app metadata.
pub const APP_COPYRIGHT: &str = "Hendrik Reh (c)2026";
/// License identifier displayed in NeonDojo's About dialog (see `LICENSE`).
pub const APP_LICENSE: &str = "NeonDojo Noncommercial License 1.1";

pub(crate) fn format_about_version(version: &VersionInfo) -> String {
    let commit = version.commit.trim();
    if commit.is_empty() {
        format!("NeonDojo {}", version.release)
    } else {
        let short: String = commit.chars().take(7).collect();
        format!("NeonDojo {} ({short})", version.release)
    }
}

/// Opens NeonDojo's About dialog showing app version/commit, tagline, engine versions,
/// technical details, diagnostics copy, copyright, and license.
fn open_about_modal_dialog(
    shell: WeakEntity<AppShell>,
    version: &VersionInfo,
    show_engines: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let about_view = cx.new(|cx| {
        crate::workspaces::extras::versions::VersionInfoView::new(
            shell,
            version.clone(),
            show_engines,
            cx,
        )
    });
    let config =
        ModalConfig::new(AppNoticeText::localized("app", "menu.about")).size(if show_engines {
            ModalSize::Standard
        } else {
            ModalSize::Compact
        });
    open_modal_dialog(
        window,
        cx,
        config,
        move |_, _| about_view.clone().into_any_element(),
        None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        None,
    );
}

/// External documentation links surfaced in the Help menu.
pub const USER_GUIDE_URL: &str = "https://hendrikreh.github.io/neondojo/user-guide/";
pub const NEONGAMMON_MANUAL_URL: &str = "https://hendrikreh.github.io/neongammon/";

#[cfg(test)]
type BootSnapshot = (
    Arc<CoreRuntime>,
    neondojo::facade::BackendFacade,
    neondojo::configuration::ConfigurationState,
);

type BootRuntime = (Arc<CoreRuntime>, neondojo::facade::BackendFacade);

/// The startup failure the shell's banner shows.
struct DbFailure {
    title: SharedString,
    text: String,
}

/// Explain why the selected library could not be opened.
fn db_failure(ctx: &DesktopAppContext, locale: Locale) -> Option<DbFailure> {
    let BackendConnectionState::Failed {
        library_path,
        message,
        library_error,
    } = &ctx.connection
    else {
        return None;
    };
    let detail = library_error.as_ref().map_or_else(
        || message.clone(),
        |error| library_error_message(locale, error),
    );
    let text = if matches!(
        library_error,
        Some(neondojo::library::OpenError::Missing { .. })
    ) {
        detail
    } else {
        format!(
            "{} ({library_path}): {detail}",
            I18n::t(locale, "library-file", "label"),
        )
    };
    Some(DbFailure {
        title: I18n::t(locale, "library-file", "title").into(),
        text,
    })
}

#[cfg(test)]
async fn boot_core_and_snapshot(
    prior_runtime: Option<Arc<CoreRuntime>>,
    core_config: neondojo::runtime::CoreConfig,
) -> anyhow::Result<BootSnapshot> {
    let (runtime, facade) = boot_core_runtime(prior_runtime, core_config).await?;
    let config_state = facade.get_configuration().await?;
    Ok((runtime, facade, config_state))
}

async fn boot_core_runtime(
    prior_runtime: Option<Arc<CoreRuntime>>,
    core_config: neondojo::runtime::CoreConfig,
) -> anyhow::Result<BootRuntime> {
    if let Some(prior) = prior_runtime {
        shutdown_core_runtime(prior).await;
    }
    let runtime = CoreRuntime::start(core_config).await?;
    let facade = runtime.facade();
    Ok((Arc::new(runtime), facade))
}

/// Canonical top-level workspaces in header tab order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkspaceId {
    Play,
    Analysis,
    Study,
    Positions,
    Library,
    Players,
    Extras,
}

impl WorkspaceId {
    /// Ordered list defining the header navigation order.
    pub const ALL: &'static [Self] = &[
        Self::Play,
        Self::Analysis,
        Self::Study,
        Self::Positions,
        Self::Library,
        Self::Players,
        Self::Extras,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Play => "play",
            Self::Analysis => "analysis",
            Self::Study => "study",
            Self::Positions => "positions",
            Self::Library => "library",
            Self::Players => "players",
            Self::Extras => "extras",
        }
    }

    pub const fn tab_element_id(self) -> &'static str {
        match self {
            Self::Play => "workspace-tab-play",
            Self::Analysis => "workspace-tab-analysis",
            Self::Study => "workspace-tab-study",
            Self::Positions => "workspace-tab-positions",
            Self::Library => "workspace-tab-library",
            Self::Players => "workspace-tab-players",
            Self::Extras => "workspace-tab-extras",
        }
    }

    /// Translation key inside the `"workspace"` message group.
    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::Play => "play",
            Self::Analysis => "analysis",
            Self::Study => "learning",
            Self::Positions => "positions",
            Self::Library => "database",
            Self::Players => "players",
            Self::Extras => "extras",
        }
    }

    /// Localized workspace name from `neondojo-i18n`.
    pub fn localized_label(self, locale: Locale) -> &'static str {
        I18n::t(locale, "workspace", self.i18n_key())
    }

    /// English default label.
    pub fn label(self) -> &'static str {
        self.localized_label(Locale::En)
    }

    pub const fn shortcut_label(self) -> &'static str {
        match self {
            Self::Play => "Cmd+1",
            Self::Analysis => "Cmd+2",
            Self::Study => "Cmd+3",
            Self::Positions => "Cmd+4",
            Self::Library => "Cmd+5",
            Self::Players => "Cmd+6",
            Self::Extras => "Cmd+7",
        }
    }

    /// Whether **Find** (⌘F) has a search field to focus here. Keep in step
    /// with [`AppShell::focus_active_search`].
    pub const fn has_search(self) -> bool {
        matches!(
            self,
            Self::Study | Self::Positions | Self::Library | Self::Players
        )
    }

    /// Whether **Reset Pane Widths** has resizable panes to reset here.
    pub const fn has_resizable_panes(self) -> bool {
        matches!(
            self,
            Self::Analysis | Self::Study | Self::Positions | Self::Library
        )
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Play => 0,
            Self::Analysis => 1,
            Self::Study => 2,
            Self::Positions => 3,
            Self::Library => 4,
            Self::Players => 5,
            Self::Extras => 6,
        }
    }

    pub const fn icon(self) -> ActionIconName {
        match self {
            Self::Play => ActionIconName::Play,
            Self::Analysis => ActionIconName::Analysis,
            Self::Study => ActionIconName::Cards,
            Self::Positions => ActionIconName::Bookmark,
            Self::Library => ActionIconName::Database,
            Self::Players => ActionIconName::View,
            Self::Extras => ActionIconName::Dice,
        }
    }

    pub const fn key_context(self) -> Option<&'static str> {
        match self {
            Self::Play => Some(crate::keybindings::CTX_PLAY),
            Self::Analysis => Some(crate::keybindings::CTX_ANALYSIS),
            Self::Study => Some(crate::keybindings::CTX_STUDY_EXERCISE),
            Self::Players => Some(crate::keybindings::CTX_PLAYERS),
            Self::Positions => Some(crate::keybindings::CTX_POSITIONS),
            Self::Library => Some(crate::keybindings::CTX_LIBRARY),
            Self::Extras => None,
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|ws| ws.id() == id)
    }
}

/// Active view inside [`AppShell`]: either the Home landing screen or a workspace.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppView {
    #[default]
    Home,
    Workspace(WorkspaceId),
}

/// Event emitted when the entire desktop shell resets workspace entities
/// (e.g. after restoring a database backup).
#[derive(Clone, Copy)]
pub(crate) enum LibraryChange {
    Switch,
    Restore,
}

enum NotesReview {
    Proceed,
    Cancel,
    KeepEditing,
}

#[derive(Debug, Clone)]
pub struct AppResetEvent {
    pub generation: u64,
    pub reason: SharedString,
}

pub use crate::i18n::UiText as AppNoticeText;

/// Global shell notice rendered in the `AppNotices` strip above workspace content.
#[derive(Debug, Clone)]
pub struct AppNotice {
    pub id: SharedString,
    pub kind: BannerKind,
    pub title: Option<AppNoticeText>,
    pub message: AppNoticeText,
    pub dismissible: bool,
}

/// Profile summary displayed by `ProfileSelector` in the app header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileHeaderSummary {
    pub name: SharedString,
    pub modified: bool,
    pub warning_count: usize,
    pub initialization_warnings: Vec<SharedString>,
    pub profiles: Vec<SharedString>,
}

impl Default for ProfileHeaderSummary {
    fn default() -> Self {
        Self {
            name: SharedString::from("Standard"),
            modified: false,
            warning_count: 0,
            initialization_warnings: Vec::new(),
            profiles: Vec::new(),
        }
    }
}

/// Engine health summary displayed in [`AppShell`]'s footer bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FooterEngineStatus {
    pub gnubg_health: EngineHealth,
    /// NeonGammon: the bundled Rust port.
    pub neongammon_health: EngineHealth,
    pub puretd_health: EngineHealth,
    pub tachiai_health: EngineHealth,
}

impl Default for FooterEngineStatus {
    fn default() -> Self {
        Self::all(EngineHealth::Unavailable)
    }
}

impl FooterEngineStatus {
    fn all(health: EngineHealth) -> Self {
        Self {
            gnubg_health: health,
            neongammon_health: health,
            puretd_health: health,
            tachiai_health: health,
        }
    }

    fn engine_label(locale: Locale, engine_name: &str, health: EngineHealth) -> String {
        let key = match health {
            EngineHealth::Ready => "app.engineConnected",
            EngineHealth::Busy => "app.healthChecking",
            EngineHealth::Warning => "app.healthCheckFailed",
            EngineHealth::Unavailable => "app.healthUnavailable",
        };
        I18n::format(locale, "app", key, &[("engine", Param::from(engine_name))])
    }
}

/// Lifecycle metadata tracked per lazily mounted workspace entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceMountMeta {
    pub workspace: WorkspaceId,
    pub entity_id: EntityId,
    pub mount_generation: u64,
    pub visit_count: usize,
    pub active: bool,
}

#[derive(Default)]
struct WorkspaceEntities {
    play: Option<Entity<PlayWorkspace>>,
    analysis: Option<Entity<AnalysisWorkspace>>,
    study: Option<Entity<StudyWorkspace>>,
    positions: Option<Entity<PositionsWorkspace>>,
    library: Option<Entity<LibraryWorkspace>>,
    players: Option<Entity<PlayersWorkspace>>,
    extras: Option<Entity<ExtrasWorkspace>>,
    meta: [Option<WorkspaceMountMeta>; 7],
}

impl WorkspaceEntities {
    fn meta(&self, id: WorkspaceId) -> Option<WorkspaceMountMeta> {
        self.meta[id.index()]
    }

    fn is_mounted(&self, id: WorkspaceId) -> bool {
        self.meta[id.index()].is_some()
    }

    fn mounted_count(&self) -> usize {
        self.meta.iter().filter(|m| m.is_some()).count()
    }

    fn clear_all(&mut self) {
        self.play = None;
        self.analysis = None;
        self.study = None;
        self.positions = None;
        self.library = None;
        self.players = None;
        self.extras = None;
        self.meta = [None; 7];
    }

    fn set_visible(&mut self, id: WorkspaceId, visible: bool, window: &mut Window, cx: &mut App) {
        if let Some(meta) = &mut self.meta[id.index()] {
            if visible && !meta.active {
                meta.visit_count += 1;
            }
            meta.active = visible;
        }
        match id {
            WorkspaceId::Play => {
                if let Some(ws) = &self.play {
                    ws.update(cx, |w, cx| w.set_visible(visible, cx));
                }
            }
            WorkspaceId::Analysis => {
                if let Some(ws) = &self.analysis {
                    ws.update(cx, |w, cx| w.set_visible(visible, window, cx));
                }
            }
            WorkspaceId::Study => {
                if let Some(ws) = &self.study {
                    ws.update(cx, |w, cx| w.set_visible(visible, cx));
                }
            }
            WorkspaceId::Positions => {
                if let Some(ws) = &self.positions {
                    ws.update(cx, |w, cx| w.set_visible(visible, cx));
                }
            }
            WorkspaceId::Library => {
                if let Some(ws) = &self.library {
                    ws.update(cx, |w, cx| w.set_visible(visible, cx));
                }
            }
            WorkspaceId::Players => {
                if let Some(ws) = &self.players {
                    ws.update(cx, |w, cx| w.set_visible(visible, cx));
                }
            }
            WorkspaceId::Extras => {
                if let Some(ws) = &self.extras {
                    ws.update(cx, |w, cx| w.set_visible(visible, cx));
                }
            }
        }
    }

    fn render_workspace(&self, id: WorkspaceId) -> Option<AnyElement> {
        let inner = match id {
            WorkspaceId::Play => self.play.clone().map(IntoElement::into_any_element),
            WorkspaceId::Analysis => self.analysis.clone().map(IntoElement::into_any_element),
            WorkspaceId::Study => self.study.clone().map(IntoElement::into_any_element),
            WorkspaceId::Positions => self.positions.clone().map(IntoElement::into_any_element),
            WorkspaceId::Library => self.library.clone().map(IntoElement::into_any_element),
            WorkspaceId::Players => self.players.clone().map(IntoElement::into_any_element),
            WorkspaceId::Extras => self.extras.clone().map(IntoElement::into_any_element),
        }?;

        Some(
            div()
                .id(SharedString::from(format!("workspace-panel-{}", id.id())))
                .test_support()
                .v_flex()
                .flex_1()
                .size_full()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .when_some(id.key_context(), |this, ctx| this.key_context(ctx))
                .child(inner)
                .into_any_element(),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HeaderPopover {
    Help,
    Profile,
}

/// The engines [`AppShell::listed_engines`] holds, in its order.
const LISTED_ENGINE_IDS: [&str; 2] = ["tachiai", "puretd"];

/// Top-level NeonDojo desktop application shell.
pub struct AppShell {
    #[cfg(test)]
    render_count: usize,
    focus_handle: FocusHandle,
    header_view: Entity<ShellHeaderView>,
    footer_view: Entity<ShellFooterView>,
    version: VersionInfo,
    view: AppView,
    workspaces: WorkspaceEntities,
    reset_generation: u64,
    boot_generation: u64,
    config_load_generation: u64,
    last_window_title: SharedString,
    notices: Vec<AppNotice>,
    recovered_notes: Vec<String>,
    benchmark_busy: bool,
    profile: ProfileHeaderSummary,
    play_defaults: Option<SavedPlayDefaults>,
    engine_status: FooterEngineStatus,
    engine_versions: (Option<String>, Option<String>),
    /// TachiAI and PureTD in the last health check's engine list, for the
    /// diagnostics report, in [`LISTED_ENGINE_IDS`] order.
    listed_engines: [EngineDiagnostics; 2],
    active_jobs: usize,
    open_popover: Option<HeaderPopover>,
    settings_modal_busy: ModalBusyLock,
    startup_profile_busy: ModalBusyLock,
    awaiting_startup_profile: bool,
    active_startup_profile_picker: Option<Entity<StartupProfilePickerView>>,
    active_settings_view: Option<Entity<SettingsDialogView>>,
    active_command_palette: Option<Entity<CommandPaletteView>>,
    pending_settings_category: Option<SettingsCategory>,
    has_open_match: bool,
    last_dropped_files: Vec<PathBuf>,
    state_persist_path: Option<PathBuf>,
    /// An exit confirmation or unsaved-notes prompt is open for this intent.
    exit_prompt_intent: Option<ExitIntent>,
    library_change_prompt: Weak<()>,
    /// The user confirmed the pending exit; it may proceed without re-prompting.
    exit_confirmed: bool,
    _config_load_task: Option<Task<()>>,
    _restore_watch_task: Option<Task<()>>,
}

impl EventEmitter<AppResetEvent> for AppShell {}

impl AppShell {
    /// Creates a new `AppShell`, focusing its root handle so global keyboard
    /// actions (`Cmd+0..7`, `Cmd+,`) work immediately.
    pub fn new(
        state_persist_path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        cx.observe_window_appearance(window, |this, window, cx| {
            NeonTheme::sync_system_appearance(window.appearance(), cx);
            this.sync_menus(cx);
            cx.notify();
        })
        .detach();

        let version = version_info();
        let initial_locale = current_locale(cx);
        let initial_palette = NeonTheme::current_palette(cx);
        let shell_weak = cx.weak_entity();
        let initial_header_state = ShellHeaderState {
            view: AppView::Home,
            profile: ProfileHeaderSummary::default(),
            open_popover: None,
            locale: initial_locale,
            palette_id: initial_palette.id,
            mode: initial_palette.mode,
        };
        let header_view =
            cx.new(|cx| ShellHeaderView::new(shell_weak.clone(), initial_header_state, cx));
        let initial_footer_state = ShellFooterState {
            engine_status: FooterEngineStatus::default(),
            active_jobs: 0,
            release: SharedString::from(version.release),
            locale: initial_locale,
            palette_id: initial_palette.id,
            mode: initial_palette.mode,
        };
        let footer_view =
            cx.new(|cx| ShellFooterView::new(shell_weak.clone(), initial_footer_state, cx));

        let shell_for_exit = shell_weak;
        exit_guard::install(
            window,
            move |intent, window, cx| {
                shell_for_exit
                    .update(cx, |shell, cx| shell.can_close_or_quit(intent, window, cx))
                    .unwrap_or(true)
            },
            cx,
        );

        let mut shell = Self {
            #[cfg(test)]
            render_count: 0,
            focus_handle,
            header_view,
            footer_view,
            version,
            view: AppView::Home,
            workspaces: WorkspaceEntities::default(),
            reset_generation: 0,
            boot_generation: 0,
            config_load_generation: 0,
            last_window_title: SharedString::from("NeonDojo"),
            notices: Vec::new(),
            recovered_notes: Vec::new(),
            benchmark_busy: false,
            profile: ProfileHeaderSummary::default(),
            play_defaults: None,
            engine_status: FooterEngineStatus::default(),
            engine_versions: (None, None),
            listed_engines: LISTED_ENGINE_IDS.map(|id| listed_engine_diagnostics(None, id)),
            active_jobs: 0,
            open_popover: None,
            settings_modal_busy: ModalBusyLock::new_entity(false, cx),
            startup_profile_busy: ModalBusyLock::new_entity(false, cx),
            awaiting_startup_profile: false,
            active_startup_profile_picker: None,
            active_settings_view: None,
            active_command_palette: None,
            pending_settings_category: None,
            has_open_match: false,
            last_dropped_files: Vec::new(),
            state_persist_path,
            exit_prompt_intent: None,
            library_change_prompt: Weak::new(),
            exit_confirmed: false,
            _config_load_task: None,
            _restore_watch_task: None,
        };
        // A window reopened after ⌘W reuses the runtime and skips the startup probe.
        if let Some(BackendConnectionState::Connected { runtime, .. }) = cx
            .try_global::<DesktopAppContext>()
            .map(|ctx| &ctx.connection)
        {
            let runtime = Arc::clone(runtime);
            shell.set_engine_status(FooterEngineStatus::all(EngineHealth::Busy), cx);
            shell.check_engine_health(runtime, cx);
        }
        shell.sync_window_title(window, cx);
        shell.sync_menus(cx);
        shell
    }

    fn sync_window_title(&mut self, window: &mut Window, cx: &App) {
        let title = match self.view {
            AppView::Home => "NeonDojo".to_owned(),
            AppView::Workspace(id) => {
                format!("NeonDojo — {}", id.localized_label(current_locale(cx)))
            }
        };
        self.last_window_title = title.clone().into();
        window.set_window_title(&title);
    }

    /// Returns `true` if the window may close or the app may quit immediately.
    /// Blocks while a modal operation is busy, triggers the unsaved-changes
    /// confirmation if the Settings dialog has dirty drafts, asks whether to
    /// save Analysis notes with unsaved changes, and otherwise asks the user to
    /// confirm closing or quitting NeonDojo.
    fn can_close_or_quit(
        &mut self,
        intent: ExitIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(open_intent) = self.exit_prompt_intent {
            if intent == ExitIntent::Quit && open_intent != ExitIntent::Quit {
                exit_guard::cancel_quit();
            }
            return false;
        }
        if self.settings_modal_busy.is_busy_cx(cx)
            || self.startup_profile_busy.is_busy_cx(cx)
            || has_busy_modal(window, cx)
            || self.library_change_prompt.upgrade().is_some()
        {
            if intent == ExitIntent::Quit {
                exit_guard::cancel_quit();
            }
            return false;
        }
        if self.request_close_dirty_settings(window, cx) {
            if intent == ExitIntent::Quit {
                exit_guard::cancel_quit();
            }
            return false;
        }
        if self.exit_confirmed {
            return true;
        }
        let unsaved = self.unsaved_note_count(cx);
        if unsaved > 0 {
            self.confirm_unsaved_notes(intent, unsaved, window, cx);
        } else {
            self.confirm_exit(intent, window, cx);
        }
        false
    }

    /// Asks the user to confirm quitting NeonDojo or closing the window.
    fn confirm_exit(&mut self, intent: ExitIntent, window: &mut Window, cx: &mut Context<Self>) {
        self.exit_prompt_intent = Some(intent);
        let confirmed = exit_guard::prompt_confirm(intent, self.active_jobs, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let confirmed = confirmed.await;
            let updated = this.update_in(cx, |shell, window, cx| {
                if confirmed {
                    shell.finish_exit(intent, window, cx);
                } else {
                    shell.cancel_exit(intent);
                }
            });
            if updated.is_err() && intent == ExitIntent::Quit {
                exit_guard::cancel_quit();
            }
        })
        .detach();
    }

    fn unsaved_note_count(&self, cx: &App) -> usize {
        self.workspaces
            .analysis
            .as_ref()
            .map_or(0, |analysis| analysis.read(cx).unsaved_note_count(cx))
    }

    pub(crate) fn request_close_dirty_settings(&self, window: &mut Window, cx: &mut App) -> bool {
        if window.has_active_dialog(cx)
            && let Some(settings) = self.active_settings_view.as_ref()
            && settings.read(cx).has_unsaved_changes()
        {
            settings.update(cx, |view, cx| view.request_close(window, cx));
            true
        } else {
            false
        }
    }

    /// Keep library replacement on hold while drafts can still be saved to
    /// the library they belong to.
    pub(crate) fn confirm_library_change(
        &mut self,
        change: LibraryChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        if self.exit_prompt_intent.is_some()
            || self.library_change_prompt.upgrade().is_some()
            || self.settings_modal_busy.is_busy_cx(cx)
            || self.request_close_dirty_settings(window, cx)
        {
            return Task::ready(false);
        }
        let count = self.unsaved_note_count(cx);
        if count == 0 {
            return Task::ready(true);
        }
        let pending = Rc::new(());
        self.library_change_prompt = Rc::downgrade(&pending);
        let (title, detail) = match change {
            LibraryChange::Switch => ("switchLibraryTitle", "exitDetail"),
            LibraryChange::Restore => ("restoreLibraryTitle", "restoreLibraryDetail"),
        };
        let generation = self.reset_generation;
        let review = self.review_unsaved_notes(title, detail, "exitDiscard", count, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let outcome = review.await;
            drop(pending);
            this.update_in(cx, |shell, window, cx| {
                if shell.reset_generation != generation {
                    return false;
                }
                if matches!(outcome, NotesReview::KeepEditing) {
                    window.close_dialog(cx);
                    shell.select_workspace(WorkspaceId::Analysis, window, cx);
                }
                matches!(outcome, NotesReview::Proceed)
            })
            .unwrap_or(false)
        })
    }

    fn confirm_unsaved_notes(
        &mut self,
        intent: ExitIntent,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.exit_prompt_intent = Some(intent);
        let (title, discard) = match intent {
            ExitIntent::Quit => ("exitQuitTitle", "exitDiscardQuit"),
            ExitIntent::CloseWindow => ("exitCloseTitle", "exitDiscardClose"),
        };
        let review = self.review_unsaved_notes(title, "exitDetail", discard, count, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let outcome = review.await;
            let updated = this.update_in(cx, |shell, window, cx| match outcome {
                NotesReview::Proceed => shell.finish_exit(intent, window, cx),
                NotesReview::Cancel => shell.cancel_exit(intent),
                NotesReview::KeepEditing => {
                    shell.cancel_exit(intent);
                    shell.select_workspace(WorkspaceId::Analysis, window, cx);
                }
            });
            if updated.is_err() && intent == ExitIntent::Quit {
                exit_guard::cancel_quit();
            }
        })
        .detach();
    }

    /// Ask about every unsaved Analysis note, and wait for an attempted save
    /// before allowing whichever operation would drop the drafts.
    fn review_unsaved_notes(
        &self,
        title: &'static str,
        detail: &'static str,
        discard_after_failure: &'static str,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<NotesReview> {
        let choice = exit_guard::prompt_unsaved_notes(title, detail, count, window, cx);
        let generation = self.reset_generation;
        cx.spawn_in(window, async move |this, cx| {
            let save = match choice.await {
                UnsavedNotesChoice::Save => this.update_in(cx, |shell, window, cx| {
                    if shell.reset_generation != generation {
                        return None;
                    }
                    shell.workspaces.analysis.as_ref().map(|analysis| {
                        analysis.update(cx, |ws, cx| ws.save_unsaved_notes(window, cx))
                    })
                }),
                UnsavedNotesChoice::Discard => return NotesReview::Proceed,
                UnsavedNotesChoice::Cancel => return NotesReview::Cancel,
            };
            let Ok(Some(save)) = save else {
                return NotesReview::Cancel;
            };
            let unsaved = save.await;
            if unsaved == 0 {
                return NotesReview::Proceed;
            }
            let discard = cx.update(|window, cx| {
                exit_guard::prompt_unsaved_notes_save_failed(
                    discard_after_failure,
                    unsaved,
                    window,
                    cx,
                )
            });
            if let Ok(discard) = discard
                && discard.await
            {
                return NotesReview::Proceed;
            }
            NotesReview::KeepEditing
        })
    }

    fn cancel_exit(&mut self, intent: ExitIntent) {
        self.exit_prompt_intent = None;
        if intent == ExitIntent::Quit {
            exit_guard::cancel_quit();
        }
    }

    fn finish_exit(&mut self, intent: ExitIntent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.recovered_notes.is_empty() {
            self.exit_prompt_intent = Some(intent);
            let choice = exit_guard::prompt_recovered_notes(window, cx);
            cx.spawn_in(window, async move |this, cx| {
                let choice = choice.await;
                let updated = this.update_in(cx, |shell, window, cx| {
                    match choice {
                        RecoveredNotesChoice::Copy => shell.copy_recovered_notes(cx),
                        RecoveredNotesChoice::Discard => shell.recovered_notes.clear(),
                        RecoveredNotesChoice::Cancel => {
                            shell.cancel_exit(intent);
                            return;
                        }
                    }
                    shell.finish_exit(intent, window, cx);
                });
                if updated.is_err() && intent == ExitIntent::Quit {
                    exit_guard::cancel_quit();
                }
            })
            .detach();
            return;
        }
        self.exit_prompt_intent = None;
        self.exit_confirmed = true;
        exit_guard::finish(intent, window, cx);
    }

    /// Asynchronously starts [`CoreRuntime`] via [`TokioBridge`] using the
    /// Whether the shell is still waiting for the user to confirm or create a
    /// configuration profile before opening the workspace.
    pub fn is_awaiting_startup_profile(&self) -> bool {
        self.awaiting_startup_profile
    }

    /// Returns the active startup profile picker entity, when open.
    pub fn active_startup_profile_picker(&self) -> Option<&Entity<StartupProfilePickerView>> {
        self.active_startup_profile_picker.as_ref()
    }

    /// Returns the current active profile summary shown in the header.
    pub fn profile_summary(&self) -> &ProfileHeaderSummary {
        &self.profile
    }

    #[cfg(test)]
    pub(crate) fn is_exit_confirmed(&self) -> bool {
        self.exit_confirmed
    }

    /// Opens the mandatory startup profile picker using the currently connected
    /// backend facade (e.g. when reopening the main window before a profile was
    /// confirmed for this launch).
    pub fn require_startup_profile_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        self.open_startup_profile_picker(
            Arc::new(FacadeStartupProfileService::new(facade)),
            window,
            cx,
        );
    }

    /// Opens the mandatory startup **Choose a profile** dialog and gates
    /// workspace interactivity until a profile is activated and applied.
    pub fn open_startup_profile_picker(
        &mut self,
        service: Arc<dyn StartupProfileService>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.awaiting_startup_profile = true;
        self.open_popover = None;
        self.sync_header_chrome(cx);
        let shell_complete = cx.entity();
        let shell_quit = cx.entity();
        let view = open_startup_profile_dialog(
            window,
            cx,
            service,
            self.startup_profile_busy.clone(),
            Rc::new(move |cfg, window, cx| {
                shell_complete.update(cx, |shell, cx| {
                    shell.complete_startup_profile_selection(cfg, window, cx);
                });
            }),
            Rc::new(move |window, cx| {
                shell_quit.update(cx, |shell, cx| {
                    shell.quit_from_startup_picker(window, cx);
                });
            }),
        );
        self.active_startup_profile_picker = Some(view);
        cx.notify();
    }

    fn complete_startup_profile_selection(
        &mut self,
        cfg: neondojo::configuration::ConfigurationState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.awaiting_startup_profile = false;
        self.active_startup_profile_picker = None;
        if cx.has_global::<DesktopAppContext>() {
            cx.update_global::<DesktopAppContext, _>(|app_ctx, _| {
                app_ctx.startup_profile_confirmed = true;
            });
        }
        self.apply_loaded_configuration(cfg, window, cx);
        crate::deck_documents::open_pending(self, window, cx);
        if let Some(analysis) = self.workspaces.analysis.as_ref()
            && analysis.read(cx).match_id.is_none()
            && let Some(sel) = cx
                .try_global::<LocalUiState>()
                .and_then(|state| state.workspace_selection)
        {
            self.has_open_match = true;
            analysis.update(cx, |ws, cx| {
                ws.open_match(
                    sel.match_id,
                    Some(sel.game_no),
                    sel.position_id,
                    sel.decision_no,
                    window,
                    cx,
                )
            });
        }
        if let Some(lib) = self.workspaces.library.clone() {
            lib.update(cx, |ws, cx| ws.refresh_on_library_mutated(cx));
        }
        if self.view == AppView::Workspace(WorkspaceId::Positions) {
            self.workspaces
                .set_visible(WorkspaceId::Positions, true, window, cx);
        }
        if let Some(category) = self.pending_settings_category.take() {
            self.open_settings_modal_at(category, window, cx);
        }
        self.sync_menus(cx);
        if !window.has_active_dialog(cx) {
            window.focus(&self.focus_handle, cx);
        }
        cx.notify();
    }

    fn quit_from_startup_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.startup_profile_busy.is_busy_cx(cx) {
            return;
        }
        self.finish_exit(ExitIntent::Quit, window, cx);
    }

    /// Starts the in-process backend (`CoreRuntime::start`) using the resolved
    /// Finder-safe bootstrap config in [`DesktopAppContext`].
    ///
    /// Records startup failures in
    /// `DesktopAppContext` so `AppShell` renders a native retry banner.
    pub fn boot_backend_async(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !cx.has_global::<DesktopAppContext>() {
            return;
        }
        if cx.global::<DesktopAppContext>().bootstrap.library.is_none() {
            self.awaiting_startup_profile = false;
            self.open_library_file_dialog(window, cx);
            return;
        }
        self.awaiting_startup_profile = true;
        self.open_popover = None;
        self.sync_header_chrome(cx);
        self.boot_generation = self.boot_generation.wrapping_add(1);
        let generation = self.boot_generation;

        let core_config = match cx.global::<DesktopAppContext>().bootstrap.to_core_config() {
            Ok(cfg) => cfg,
            Err(err) => {
                self.awaiting_startup_profile = false;
                let prior = cx.update_global::<DesktopAppContext, _>(|app_ctx, _| {
                    let prior = app_ctx.take_runtime_for_shutdown();
                    app_ctx.set_failed_error(&err);
                    prior
                });
                if let Some(prior) = prior {
                    if cx.try_global::<TokioBridge>().is_some() {
                        drop(TokioBridge::handle(cx).spawn(shutdown_core_runtime(prior)));
                    } else {
                        prior.shutdown_token().cancel();
                    }
                }
                self.set_engine_status(FooterEngineStatus::all(EngineHealth::Unavailable), cx);
                return;
            }
        };

        let (prior_runtime, themes_dir_for_scan, atlas_for_scan) = cx
            .update_global::<DesktopAppContext, _>(|app_ctx, _| {
                let prior = app_ctx.take_runtime_for_connecting();
                let themes_dir = app_ctx.bootstrap.custom_themes_dir.clone();
                let atlas = Arc::clone(&app_ctx.board_atlas);
                (prior, themes_dir, atlas)
            });
        self.set_engine_status(FooterEngineStatus::all(EngineHealth::Busy), cx);

        if let Some(themes_dir) = themes_dir_for_scan
            && cx.try_global::<TokioBridge>().is_some()
        {
            let theme_task = TokioBridge::spawn_read(cx, async move {
                tokio::task::spawn_blocking(move || {
                    neondojo_board::discover_bgblitz_themes(&themes_dir).ok()
                })
                .await
                .ok()
                .flatten()
            });
            cx.spawn_in(window, async move |this, cx| {
                let Ok(Some(discovery)) = theme_task.await else {
                    return;
                };
                if let Ok(mut guard) = atlas_for_scan.lock() {
                    guard.merge_bgblitz_entries(discovery.entries);
                    guard.set_bgblitz_scan_warnings(discovery.warnings);
                }
                let _ = this.update_in(cx, |_, _, cx| {
                    neondojo_board::BoardAtlasGeneration::bump(cx);
                    cx.notify();
                });
            })
            .detach();
        }

        let assessment_settings = cx.background_executor().spawn(async {
            use crate::settings::provider::{
                credentials_path, load_credentials, load_prompts, prompts_path,
            };
            match credentials_path() {
                Some(path) => (load_credentials(&path), load_prompts(&prompts_path(&path))),
                None => (Ok(None), Ok(Default::default())),
            }
        });
        let task = TokioBridge::spawn_write(cx, async move {
            let mut core_config = core_config;
            let (credentials, prompts) = assessment_settings.await;
            core_config.desktop_provider = match credentials {
                Ok(provider) => provider,
                Err(_) => {
                    tracing::warn!("AI assessment credentials file could not be read");
                    Some(neondojo::match_assessment::AssessmentProvider::unavailable())
                }
            };
            let (runtime, facade) = boot_core_runtime(prior_runtime, core_config).await?;
            if prompts.is_err() {
                tracing::warn!("AI assessment prompt library could not be read");
            }
            facade.state().set_assessment_prompts(prompts.ok());
            Ok::<_, anyhow::Error>((runtime, facade))
        });

        cx.spawn_in(window, async move |this, cx| {
            let result = task
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            let _ = this.update_in(cx, |shell, window, cx| {
                if shell.boot_generation != generation {
                    if let Ok((stale_runtime, _)) = result {
                        if cx.try_global::<TokioBridge>().is_some() {
                            drop(
                                TokioBridge::handle(cx).spawn(shutdown_core_runtime(stale_runtime)),
                            );
                        } else {
                            stale_runtime.shutdown_token().cancel();
                        }
                    }
                    return;
                }
                if let Some(mut app_ctx) = cx.try_global::<DesktopAppContext>().cloned() {
                    match result {
                        Ok((runtime, facade)) => {
                            let restore_rx = facade.state().subscribe_database_restores();
                            if let Err(error) = app_ctx.remember_default_library() {
                                shell.awaiting_startup_profile = false;
                                shell.set_engine_status(
                                    FooterEngineStatus::all(EngineHealth::Unavailable),
                                    cx,
                                );
                                app_ctx.set_failed_error(&anyhow::Error::from(error));
                                cx.set_global(app_ctx);
                                drop(TokioBridge::handle(cx).spawn(shutdown_core_runtime(runtime)));
                                cx.notify();
                                return;
                            }
                            shell.check_engine_health(Arc::clone(&runtime), cx);
                            app_ctx.set_connected(runtime, facade.clone());
                            cx.set_global(app_ctx);
                            shell.watch_database_restores(restore_rx, true, window, cx);
                            shell.open_startup_profile_picker(
                                Arc::new(FacadeStartupProfileService::new(facade)),
                                window,
                                cx,
                            );
                        }
                        Err(err) => {
                            shell.awaiting_startup_profile = false;
                            app_ctx.set_failed_error(&err);
                            cx.set_global(app_ctx);
                            if err.downcast_ref::<neondojo::library::OpenError>().is_some() {
                                shell.open_library_file_dialog(window, cx);
                            }
                            shell.set_engine_status(
                                FooterEngineStatus::all(EngineHealth::Unavailable),
                                cx,
                            );
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn check_engine_health(&self, runtime: Arc<CoreRuntime>, cx: &mut Context<Self>) {
        let facade = runtime.facade();
        let runtime = Arc::downgrade(&runtime);
        let read = TokioBridge::spawn_read(cx, async move { facade.list_engines().await });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |shell, cx| {
                if !matches!(&cx.global::<DesktopAppContext>().connection,
                    BackendConnectionState::Connected { runtime: active, .. }
                    if runtime.ptr_eq(&Arc::downgrade(active)))
                {
                    return;
                }
                let health = |id: &str| match &result {
                    Ok(Ok(list))
                        if list
                            .iter()
                            .any(|engine| engine.id == id && engine.available) =>
                    {
                        EngineHealth::Ready
                    }
                    Ok(Ok(_)) => EngineHealth::Unavailable,
                    _ => EngineHealth::Warning,
                };
                if let Ok(Ok(list)) = &result {
                    shell.engine_versions = (
                        list.iter()
                            .find(|e| e.id == "gnubg")
                            .and_then(|e| e.version.clone()),
                        list.iter()
                            .find(|e| e.id == "neongammon")
                            .and_then(|e| e.version.clone()),
                    );
                } else if let Ok(Err(err)) = &result {
                    record_domain_error(err);
                }
                // A failed check lists no engine.
                let listed = match &result {
                    Ok(Ok(list)) => list.as_slice(),
                    _ => &[],
                };
                shell.listed_engines =
                    LISTED_ENGINE_IDS.map(|id| listed_engine_diagnostics(Some(listed), id));
                shell.set_engine_status(
                    FooterEngineStatus {
                        // Settings can verify GNUbg while the startup probe is running.
                        gnubg_health: if shell.engine_status.gnubg_health == EngineHealth::Busy {
                            health("gnubg")
                        } else {
                            shell.engine_status.gnubg_health
                        },
                        neongammon_health: health("neongammon"),
                        puretd_health: health("puretd"),
                        tachiai_health: health("tachiai"),
                    },
                    cx,
                );
            });
        })
        .detach();
    }

    /// Applies a loaded [`neondojo::configuration::ConfigurationState`] snapshot
    /// to shell chrome, active locale, theme palette/mode, board artwork config,
    /// play defaults, and window title.
    pub(crate) fn apply_loaded_configuration(
        &mut self,
        cfg: neondojo::configuration::ConfigurationState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::app_context::RatingPreference::publish(
            &cfg.current_configuration.analysis.pr_method,
            cx,
        );
        crate::app_context::AnalysisThresholds::publish(
            cfg.current_configuration.analysis.error_thresholds,
            cx,
        );
        self.set_play_defaults(
            SavedPlayDefaults::from_profile(&cfg.current_configuration.play, cfg.revision),
            cx,
        );
        self.profile = ProfileHeaderSummary {
            name: SharedString::from(cfg.active_profile.name),
            modified: cfg.dirty,
            warning_count: 0,
            initialization_warnings: Vec::new(),
            profiles: vec![SharedString::from(
                cfg.profile
                    .as_ref()
                    .map(|p| p.name.clone())
                    .unwrap_or_default(),
            )]
            .into_iter()
            .filter(|name| !name.is_empty())
            .collect(),
        };
        let palette_id = crate::settings::draft_guard::ui_theme_to_palette_id(
            &cfg.current_configuration.appearance.ui_theme,
        );
        let mode = crate::settings::draft_guard::config_mode_to_theme_mode(
            &cfg.current_configuration.appearance.mode,
        );
        let locale = crate::settings::draft_guard::config_locale_to_locale(
            &cfg.current_configuration.general.locale,
        );
        let board_cfg = crate::settings::board::appearance_to_board_config(
            &cfg.current_configuration.appearance,
        );
        if let Some(mut ctx) = cx.try_global::<DesktopAppContext>().cloned() {
            ctx.board_config = board_cfg.clone();
            cx.set_global(ctx);
        }
        if let Some(mut state) = cx.try_global::<LocalUiState>().cloned() {
            state.board_theme = board_cfg.board_theme.clone();
            state.move_preview_arrow_color = board_cfg.move_preview_arrow_color.clone();
            state.move_preview_arrow_opacity = board_cfg.move_preview_arrow_opacity;
            state.locale = locale.code().to_string();
            cx.set_global(state);
        }
        if let Some(play) = self.workspaces.play.clone() {
            play.update(cx, |ws, cx| {
                ws.set_theme_config(board_cfg.clone(), cx);
            });
        }
        if let Some(analysis) = self.workspaces.analysis.clone() {
            analysis.update(cx, |ws, cx| {
                ws.set_theme_config(board_cfg.clone(), cx);
            });
        }
        if let Some(study) = self.workspaces.study.clone() {
            study.update(cx, |ws, cx| ws.set_theme_config(board_cfg, cx));
        }
        crate::i18n::set_locale(locale, cx);
        self.apply_appearance(palette_id, mode, window, cx);
        self.sync_header_chrome(cx);
        self.sync_footer_chrome(cx);
        self.sync_window_title(window, cx);
        self.sync_menus(cx);
    }

    /// Reloads active profile, locale, theme, board config, and play defaults
    /// from the live database (e.g. after a database backup restore).
    pub fn load_initial_configuration(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.config_load_generation = self.config_load_generation.wrapping_add(1);
        let generation = self.config_load_generation;

        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        if cx.try_global::<TokioBridge>().is_none() {
            return;
        }

        let read = TokioBridge::spawn_read(cx, async move { facade.get_configuration().await });
        self._config_load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if shell.config_load_generation != generation {
                    return;
                }
                match result {
                    Ok(Ok(cfg)) => {
                        shell.apply_loaded_configuration(cfg, window, cx);
                        cx.notify();
                    }
                    Ok(Err(err)) => {
                        record_domain_error(&err);
                        tracing::warn!(
                            kind = ?err.kind,
                            code = ?err.body.code,
                            "failed to reload configuration from database"
                        );
                    }
                    Err(err) => {
                        tracing::warn!("configuration reload task failed: {err}");
                    }
                }
            });
        }));
    }

    /// Subscribes `AppShell` to library restore notifications so
    /// out-of-band restores trigger a full shell reset while self-triggered
    /// in-app restores are deduplicated via [`DesktopAppContext::restore_sync`].
    pub fn watch_database_restores(
        &mut self,
        mut rx: tokio::sync::watch::Receiver<()>,
        skip_initial_connect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._restore_watch_task = Some(cx.spawn_in(window, async move |this, cx| {
            let mut skip_first = skip_initial_connect;
            while rx.changed().await.is_ok() {
                if skip_first {
                    skip_first = false;
                    continue;
                }
                let Ok(should_reset) = cx.update(|_, cx| {
                    cx.try_global::<DesktopAppContext>()
                        .is_none_or(|ctx| ctx.restore_sync.should_trigger_out_of_band_reset())
                }) else {
                    break;
                };
                if !should_reset {
                    continue;
                }
                if this
                    .update_in(cx, |shell, window, cx| {
                        shell.recover_notes_after_external_restore(cx);
                        shell.trigger_app_reset("backup_restore", window, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn recover_notes_after_external_restore(&mut self, cx: &App) {
        let Some(analysis) = self.workspaces.analysis.as_ref() else {
            return;
        };
        let drafts = analysis.read(cx).notes_drafts.read(cx);
        for key in drafts.dirty_keys() {
            if let Some(draft) = drafts.get(key) {
                self.recovered_notes.push(format!(
                    "{:?} {}\n{}\n{}",
                    key.kind,
                    key.target_id,
                    draft.tags.join(", "),
                    draft.comment,
                ));
            }
        }
    }

    fn copy_recovered_notes(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.recovered_notes.join("\n\n")));
        self.recovered_notes.clear();
        cx.notify();
    }

    pub fn active_view(&self) -> AppView {
        self.view
    }

    pub fn mounted_workspace_count(&self) -> usize {
        self.workspaces.mounted_count()
    }

    pub fn workspace_mount_meta(&self, id: WorkspaceId) -> Option<WorkspaceMountMeta> {
        self.workspaces.meta(id)
    }

    pub fn play_workspace(&self) -> Option<Entity<PlayWorkspace>> {
        self.workspaces.play.clone()
    }

    pub fn analysis_workspace(&self) -> Option<Entity<AnalysisWorkspace>> {
        self.workspaces.analysis.clone()
    }

    pub fn study_workspace(&self) -> Option<Entity<StudyWorkspace>> {
        self.workspaces.study.clone()
    }

    pub fn positions_workspace(&self) -> Option<Entity<PositionsWorkspace>> {
        self.workspaces.positions.clone()
    }

    pub fn library_workspace(&self) -> Option<Entity<LibraryWorkspace>> {
        self.workspaces.library.clone()
    }

    pub fn players_workspace(&self) -> Option<Entity<PlayersWorkspace>> {
        self.workspaces.players.clone()
    }

    pub fn extras_workspace(&self) -> Option<Entity<ExtrasWorkspace>> {
        self.workspaces.extras.clone()
    }

    pub fn is_benchmark_busy(&self) -> bool {
        self.benchmark_busy
    }

    pub fn has_open_match(&self) -> bool {
        self.has_open_match
    }

    pub fn reset_generation(&self) -> u64 {
        self.reset_generation
    }

    pub fn config_load_generation(&self) -> u64 {
        self.config_load_generation
    }

    pub fn last_window_title(&self) -> &str {
        self.last_window_title.as_ref()
    }

    pub fn notices(&self) -> &[AppNotice] {
        &self.notices
    }

    pub fn last_dropped_files(&self) -> &[PathBuf] {
        &self.last_dropped_files
    }

    pub fn settings_modal_busy_lock(&self) -> ModalBusyLock {
        self.settings_modal_busy.clone()
    }

    pub fn active_settings_view(&self) -> Option<Entity<SettingsDialogView>> {
        self.active_settings_view.clone()
    }

    pub fn set_benchmark_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.benchmark_busy = busy;
        cx.notify();
    }

    pub fn set_profile_summary(&mut self, profile: ProfileHeaderSummary, cx: &mut Context<Self>) {
        self.profile = profile;
        self.sync_header_chrome(cx);
        self.sync_menus(cx);
        cx.notify();
    }

    pub(crate) fn set_gnubg_availability(&mut self, available: bool, cx: &mut Context<Self>) {
        let health = if available {
            EngineHealth::Ready
        } else {
            EngineHealth::Unavailable
        };
        if self.engine_status.gnubg_health != health {
            let mut status = self.engine_status.clone();
            status.gnubg_health = health;
            self.set_engine_status(status, cx);
        }
    }

    pub fn set_engine_status(&mut self, status: FooterEngineStatus, cx: &mut Context<Self>) {
        self.engine_status = status;
        self.sync_footer_chrome(cx);
        cx.notify();
    }

    fn set_open_popover(&mut self, popover: Option<HeaderPopover>, cx: &mut Context<Self>) {
        if self.awaiting_startup_profile && popover.is_some() {
            return;
        }
        if self.open_popover != popover {
            self.open_popover = popover;
            self.sync_header_chrome(cx);
            cx.notify();
        }
    }

    pub fn push_notice(&mut self, notice: AppNotice, cx: &mut Context<Self>) {
        self.notices.retain(|existing| existing.id != notice.id);
        self.notices.push(notice);
        cx.notify();
    }

    pub fn dismiss_notice(&mut self, id: &str, cx: &mut Context<Self>) {
        self.notices.retain(|n| n.id.as_ref() != id);
        cx.notify();
    }

    fn subscribe_workspace<W: EventEmitter<WorkspaceEvent> + 'static>(
        entity: &Entity<W>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe_in(
            entity,
            window,
            |shell, emitter, event: &WorkspaceEvent, window, cx| {
                shell.handle_workspace_event_from(
                    event.clone(),
                    Some(emitter.entity_id()),
                    window,
                    cx,
                );
            },
        )
        .detach();
    }

    fn ensure_workspace(
        &mut self,
        target: WorkspaceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspaces.is_mounted(target) {
            return;
        }
        let generation = self.reset_generation;
        let entity_id = match target {
            WorkspaceId::Play => {
                let entity = cx.new(|cx| PlayWorkspace::new(window, cx));
                if let Some(defaults) = self.play_defaults {
                    entity.update(cx, |ws, cx| ws.set_play_defaults(defaults, cx));
                }
                Self::subscribe_workspace(&entity, window, cx);
                let id = entity.entity_id();
                self.workspaces.play = Some(entity);
                id
            }
            WorkspaceId::Analysis => {
                let entity = cx.new(|cx| AnalysisWorkspace::new(window, cx));
                let mut can_rollout = entity.read(cx).can_rollout_cube();
                cx.observe(&entity, move |shell, analysis, cx| {
                    let available = analysis.read(cx).can_rollout_cube();
                    if can_rollout != available {
                        can_rollout = available;
                        shell.sync_menus(cx);
                        cx.notify();
                    }
                })
                .detach();
                Self::subscribe_workspace(&entity, window, cx);
                let id = entity.entity_id();
                self.workspaces.analysis = Some(entity);
                id
            }
            WorkspaceId::Study => {
                let entity = cx.new(|cx| StudyWorkspace::new(window, cx));
                Self::subscribe_workspace(&entity, window, cx);
                let id = entity.entity_id();
                self.workspaces.study = Some(entity);
                id
            }
            WorkspaceId::Positions => {
                let entity = cx.new(|cx| PositionsWorkspace::new(window, cx));
                Self::subscribe_workspace(&entity, window, cx);
                let id = entity.entity_id();
                self.workspaces.positions = Some(entity);
                id
            }
            WorkspaceId::Library => {
                let entity = cx.new(|cx| LibraryWorkspace::new(window, cx));
                Self::subscribe_workspace(&entity, window, cx);
                let id = entity.entity_id();
                self.workspaces.library = Some(entity);
                id
            }
            WorkspaceId::Players => {
                let entity = cx.new(|cx| PlayersWorkspace::new(window, cx));
                Self::subscribe_workspace(&entity, window, cx);
                let id = entity.entity_id();
                self.workspaces.players = Some(entity);
                id
            }
            WorkspaceId::Extras => {
                let shell = cx.weak_entity();
                let entity = cx.new(|cx| ExtrasWorkspace::new(window, Some(shell), cx));
                Self::subscribe_workspace(&entity, window, cx);
                let id = entity.entity_id();
                self.workspaces.extras = Some(entity);
                id
            }
        };
        self.workspaces.meta[target.index()] = Some(WorkspaceMountMeta {
            workspace: target,
            entity_id,
            mount_generation: generation,
            visit_count: 1,
            active: true,
        });
    }

    /// Routes typed [`WorkspaceEvent`]s emitted by any mounted workspace.
    pub fn handle_workspace_event(
        &mut self,
        event: WorkspaceEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_workspace_event_from(event, None, window, cx);
    }

    fn handle_workspace_event_from(
        &mut self,
        event: WorkspaceEvent,
        origin: Option<gpui_kit::EntityId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.awaiting_startup_profile {
            return;
        }
        match event {
            WorkspaceEvent::ImportMatchFiles(batch) => {
                self.handle_dropped_matches(batch, window, cx)
            }
            WorkspaceEvent::OpenMatchInAnalysis {
                match_id,
                game_no,
                position_id,
                decision_no,
            } => {
                self.has_open_match = true;
                self.select_workspace(WorkspaceId::Analysis, window, cx);
                if let Some(analysis) = self.workspaces.analysis.clone() {
                    analysis.update(cx, |ws, cx| {
                        ws.open_match(match_id, game_no, position_id, decision_no, window, cx);
                    });
                }
            }
            WorkspaceEvent::OpenRecordedMoveInAnalysis {
                match_id,
                game_no,
                move_id,
            } => {
                self.has_open_match = true;
                self.select_workspace(WorkspaceId::Analysis, window, cx);
                if let Some(analysis) = self.workspaces.analysis.clone() {
                    analysis.update(cx, |ws, cx| {
                        ws.open_recorded_move(match_id, game_no, move_id, window, cx);
                    });
                }
            }
            WorkspaceEvent::OpenPlaySession { session_id, resume } => {
                self.select_workspace(WorkspaceId::Play, window, cx);
                if let Some(play) = self.workspaces.play.clone() {
                    play.update(cx, |ws, cx| {
                        ws.open_session(session_id, resume, window, cx);
                    });
                }
            }
            WorkspaceEvent::OpenLibraryDatabase { database_id } => {
                self.select_workspace(WorkspaceId::Library, window, cx);
                if let Some(library) = &self.workspaces.library {
                    library.update(cx, |ws, cx| ws.open_database(Some(database_id), cx));
                }
            }
            WorkspaceEvent::SearchPositionInLibrary { position_id } => {
                self.select_workspace(WorkspaceId::Library, window, cx);
                if let Some(library) = self.workspaces.library.clone() {
                    library.update(cx, |ws, cx| {
                        ws.apply_position_search(position_id, cx);
                    });
                }
            }
            WorkspaceEvent::StartBulkAnalysis { match_ids } => {
                self.select_workspace(WorkspaceId::Library, window, cx);
                if let Some(library) = self.workspaces.library.clone() {
                    library.update(cx, |ws, cx| {
                        ws.start_bulk_analysis(match_ids, cx);
                    });
                }
            }
            WorkspaceEvent::OpenExtrasTool { tool } => {
                if tool.eq_ignore_ascii_case("versions") {
                    if !window.has_active_dialog(cx) {
                        self.open_about_modal(window, cx);
                    }
                    return;
                }
                self.select_workspace(WorkspaceId::Extras, window, cx);
                if let Some(extras) = self.workspaces.extras.clone() {
                    extras.update(cx, |ws, cx| {
                        ws.select_tool(tool.as_ref(), cx);
                    });
                }
            }
            WorkspaceEvent::OpenSettings { category } => {
                self.open_settings_modal_at(category, window, cx);
            }
            WorkspaceEvent::OpenStudyReport { match_id } => {
                self.select_workspace(WorkspaceId::Study, window, cx);
                if let Some(study) = self.workspaces.study.clone() {
                    study.update(cx, |ws, cx| {
                        ws.open_report_for_match(match_id, cx);
                    });
                }
            }
            WorkspaceEvent::OpenPlayer { selection, tab } => {
                self.select_workspace(WorkspaceId::Players, window, cx);
                if let Some(players) = self.workspaces.players.clone() {
                    players.update(cx, |ws, cx| {
                        ws.open_player_selection(selection, tab, window, cx);
                    });
                }
            }
            WorkspaceEvent::SearchDecisions(preset) => {
                self.select_workspace(WorkspaceId::Positions, window, cx);
                if let Some(positions) = self.workspaces.positions.clone() {
                    positions.update(cx, |ws, cx| {
                        ws.search_decisions(preset, window, cx);
                    });
                }
            }
            WorkspaceEvent::GnubgAvailability(available) => {
                self.set_gnubg_availability(available, cx)
            }
            WorkspaceEvent::AnalysisMatchChanged => {
                self.sync_menus(cx);
                cx.notify();
            }
            WorkspaceEvent::AnalysisJobChanged { active_jobs, .. } => {
                if self.active_jobs != active_jobs {
                    self.active_jobs = active_jobs;
                    self.sync_footer_chrome(cx);
                }
                if let Some(library) = self.workspaces.library.clone() {
                    library.update(cx, |ws, cx| ws.refresh_on_library_mutated(cx));
                }
                if let Some(players) = self.workspaces.players.clone() {
                    players.update(cx, |ws, cx| ws.mark_dirty_or_refresh(cx));
                }
                if let Some(study) = self.workspaces.study.clone() {
                    study.update(cx, |ws, cx| ws.mark_dirty_or_refresh(cx));
                }
                if let Some(positions) = self.workspaces.positions.clone() {
                    positions.update(cx, |ws, cx| ws.mark_dirty_or_refresh(cx));
                }
            }
            WorkspaceEvent::LibraryMutated { changed } => {
                if let Some(library) = self.workspaces.library.clone()
                    && origin != Some(library.entity_id())
                {
                    library.update(cx, |ws, cx| ws.refresh_on_library_mutated(cx));
                }
                if let Some(analysis) = self.workspaces.analysis.clone() {
                    analysis.update(cx, |ws, cx| ws.on_library_changed(&changed, cx));
                }
                if let Some(players) = self.workspaces.players.clone() {
                    players.update(cx, |ws, cx| ws.mark_dirty_or_refresh(cx));
                }
                if let Some(study) = self.workspaces.study.clone() {
                    study.update(cx, |ws, cx| ws.mark_dirty_or_refresh(cx));
                }
                if let Some(positions) = self.workspaces.positions.clone() {
                    positions.update(cx, |ws, cx| ws.mark_dirty_or_refresh(cx));
                }
            }
            WorkspaceEvent::AnnotationSaved { .. } => {
                if let Some(library) = self.workspaces.library.clone() {
                    library.update(cx, |ws, cx| ws.refresh_on_library_mutated(cx));
                }
                if let Some(positions) = self.workspaces.positions.clone() {
                    positions.update(cx, |ws, cx| ws.mark_dirty_or_refresh(cx));
                }
            }
            WorkspaceEvent::MyPlayerProfileChanged => {
                if let Some(study) = self.workspaces.study.clone() {
                    study.update(cx, |ws, cx| ws.mark_dirty_or_refresh(cx));
                }
                if let Some(positions) = self.workspaces.positions.clone() {
                    positions.update(cx, |ws, cx| ws.mark_dirty_or_refresh(cx));
                }
            }
            WorkspaceEvent::PlaySwitchedToCompetition { match_id } => {
                if let Some(analysis) = self.workspaces.analysis.clone() {
                    analysis.update(cx, |ws, cx| ws.invalidate_match(match_id, cx));
                }
            }
            WorkspaceEvent::TriggerAppReset { reason } => {
                self.trigger_app_reset(reason, window, cx);
            }
            WorkspaceEvent::ShowNotice(notice) => {
                self.push_notice(notice, cx);
            }
            WorkspaceEvent::SetBenchmarkBusy(busy) => {
                self.set_benchmark_busy(busy, cx);
            }
        }
    }

    /// Prompts via native macOS file/folder picker and imports selected paths
    /// directly through [`LibraryWorkspace`].
    pub fn prompt_import_paths(
        &mut self,
        directories: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.awaiting_startup_profile {
            return;
        }
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.select_workspace(WorkspaceId::Library, window, cx);
                if let Some(library) = shell.workspaces.library.clone() {
                    library.update(cx, |ws, cx| ws.import_paths(paths, cx));
                }
            });
        })
        .detach();
    }

    /// Navigates to the Home landing screen while preserving all mounted workspaces.
    pub fn go_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let AppView::Workspace(prev) = self.view {
            self.workspaces.set_visible(prev, false, window, cx);
        }
        self.open_popover = None;
        self.view = AppView::Home;
        self.sync_header_chrome(cx);
        self.sync_menus(cx);
        cx.notify();
    }

    fn go_home_and_restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.awaiting_startup_profile {
            return;
        }
        let prev_workspace_had_focus = self
            .active_workspace_focus_handle(cx)
            .is_some_and(|handle| handle.contains_focused(window, cx));
        self.go_home(window, cx);
        self.sync_window_title(window, cx);
        if prev_workspace_had_focus && !window.has_active_dialog(cx) {
            window.focus(&self.focus_handle, cx);
        }
    }

    /// Returns the focus handle of the active workspace when that workspace
    /// owns keyboard shortcuts and should hold focus.
    ///
    /// Respects the Play empty-state focus exception (`docs/ui-navigation.md`):
    /// when Playing has no active session, returns `None` so entering empty Play
    /// never steals focus from header navigation.
    pub fn active_workspace_focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        match self.view {
            AppView::Workspace(WorkspaceId::Play) => self.workspaces.play.as_ref().and_then(|ws| {
                let ws = ws.read(cx);
                ws.session(cx).is_some().then(|| ws.focus_handle(cx))
            }),
            AppView::Workspace(WorkspaceId::Analysis) => self
                .workspaces
                .analysis
                .as_ref()
                .map(|ws| ws.read(cx).focus_handle(cx)),
            AppView::Workspace(WorkspaceId::Study) => self
                .workspaces
                .study
                .as_ref()
                .map(|ws| ws.read(cx).focus_handle(cx)),
            AppView::Workspace(WorkspaceId::Players) => self
                .workspaces
                .players
                .as_ref()
                .map(|ws| ws.read(cx).focus_handle(cx)),
            AppView::Workspace(WorkspaceId::Library) => self
                .workspaces
                .library
                .as_ref()
                .map(|ws| ws.read(cx).focus_handle(cx)),
            _ => None,
        }
    }

    /// Focuses the active workspace's shortcut handle without calling
    /// `cx.notify()` on parent views, unless a modal dialog is open or the
    /// active view has no dedicated workspace focus handle (including empty Play).
    pub fn focus_active_workspace(&self, window: &mut Window, cx: &mut App) {
        if window.has_active_dialog(cx) {
            return;
        }
        if let Some(handle) = self.active_workspace_focus_handle(cx) {
            window.focus(&handle, cx);
        }
    }

    /// Navigates to a workspace, lazily creating its entity on first visit
    /// and retaining its state across subsequent tab switches.
    pub fn select_workspace(
        &mut self,
        target: WorkspaceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.awaiting_startup_profile {
            return;
        }
        let prev_workspace_had_focus = self
            .active_workspace_focus_handle(cx)
            .is_some_and(|handle| handle.contains_focused(window, cx));

        if let AppView::Workspace(prev) = self.view {
            if prev == target {
                self.set_open_popover(None, cx);
                self.focus_active_workspace(window, cx);
                cx.notify();
                return;
            }
            self.workspaces.set_visible(prev, false, window, cx);
        }

        self.ensure_workspace(target, window, cx);
        self.workspaces.set_visible(target, true, window, cx);

        self.open_popover = None;
        self.view = AppView::Workspace(target);
        self.sync_header_chrome(cx);
        if self.active_workspace_focus_handle(cx).is_some() {
            self.focus_active_workspace(window, cx);
        } else if prev_workspace_had_focus && !window.has_active_dialog(cx) {
            window.focus(&self.focus_handle, cx);
        }
        self.sync_window_title(window, cx);
        self.sync_menus(cx);
        cx.notify();
    }

    /// Resets all mounted workspace entities (e.g. after database backup restore),
    /// clears stale local selection state, surfaces localized confirmation for
    /// backup restores, reloads configuration from the live database, syncs the
    /// window title, and emits [`AppResetEvent`].
    pub fn trigger_app_reset(
        &mut self,
        reason: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reason = reason.into();
        self.reset_generation += 1;
        self.workspaces.clear_all();
        self.play_defaults = None;
        self.has_open_match = false;
        self.active_jobs = 0;
        self.notices.clear();
        let backup_notice = match reason.as_ref() {
            "backup_restore" => Some(("backup-restored", "done")),
            "library_previous" => Some(("library-previous", "previousDone")),
            _ => None,
        };
        if let Some((id, message)) = backup_notice {
            self.notices.push(AppNotice {
                id: id.into(),
                kind: BannerKind::Success,
                title: Some(AppNoticeText::localized("database-backup", "title")),
                message: AppNoticeText::localized("database-backup", message),
                dismissible: true,
            });
        }
        self.open_popover = None;
        self.view = AppView::Home;
        if let Some(mut state) = cx.try_global::<LocalUiState>().cloned() {
            let cleared =
                state.workspace_selection.take().is_some() | state.play_session_id.take().is_some();
            if cleared {
                if let Some(path) = &self.state_persist_path {
                    state.save_debounced(path);
                }
                cx.set_global(state);
            }
        }
        if let Some(mut ctx) = cx.try_global::<DesktopAppContext>().cloned() {
            ctx.reset_generation = self.reset_generation;
            cx.set_global(ctx);
        }
        self.sync_header_chrome(cx);
        self.sync_footer_chrome(cx);
        self.sync_window_title(window, cx);
        self.sync_menus(cx);
        self.load_initial_configuration(window, cx);
        cx.emit(AppResetEvent {
            generation: self.reset_generation,
            reason,
        });
        cx.notify();
    }

    /// Applies a new interface palette and/or display mode, projects it onto
    /// `gpui-kit`, persists `LocalUiState` if configured, and refreshes macOS menus.
    pub fn apply_appearance(
        &mut self,
        palette_id: NeonPaletteId,
        mode: ThemeMode,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let system_dark = ResolvedMode::from_window_appearance(window.appearance()).is_dark();
        NeonTheme::set(palette_id, mode, system_dark, cx);
        if let Some(state) = cx.try_global::<LocalUiState>().cloned() {
            let mut updated = state;
            updated.appearance.theme = palette_id;
            updated.appearance.mode = mode;
            if let Some(path) = &self.state_persist_path {
                updated.save_debounced(path);
            }
            cx.set_global(updated);
        }
        self.sync_menus(cx);
        cx.notify();
    }

    /// Opens the full 7-category Settings & Profiles modal dialog.
    pub fn open_settings_modal_at(
        &mut self,
        category: SettingsCategory,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_open_popover(None, cx);
        if self.awaiting_startup_profile
            || self.settings_modal_busy.is_busy_cx(cx)
            || window.has_active_dialog(cx)
        {
            return;
        }
        if let Some(app) = cx.try_global::<DesktopAppContext>() {
            if app.connection.is_connecting() {
                self.pending_settings_category = Some(category);
                return;
            }
            if app.connection.failure().is_some() {
                self.pending_settings_category = Some(category);
                self.open_library_file_dialog(window, cx);
                return;
            }
        }
        let facade = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade());
        let shell_entity = cx.entity();
        let shell_on_close = shell_entity.clone();

        let view = open_settings_dialog(
            window,
            cx,
            category,
            facade,
            self.state_persist_path.clone(),
            self.settings_modal_busy.clone(),
            Some(Rc::new(move |applied: AppliedSettingsEvent, window, cx| {
                shell_entity.update(cx, |shell, cx| {
                    shell.set_play_defaults(applied.play_defaults, cx);
                    shell.profile.name = applied.active_profile_name;
                    shell.profile.modified = applied.profile_modified;
                    if let Some(mut ctx) = cx.try_global::<DesktopAppContext>().cloned() {
                        ctx.board_config = applied.board_config.clone();
                        cx.set_global(ctx);
                    }
                    if let Some(play) = shell.workspaces.play.clone() {
                        play.update(cx, |ws, cx| {
                            ws.set_theme_config(applied.board_config.clone(), cx);
                        });
                    }
                    if let Some(analysis) = shell.workspaces.analysis.clone() {
                        analysis.update(cx, |ws, cx| {
                            ws.set_theme_config(applied.board_config.clone(), cx);
                        });
                    }
                    if let Some(study) = shell.workspaces.study.clone() {
                        study.update(cx, |ws, cx| {
                            ws.set_theme_config(applied.board_config.clone(), cx);
                            // My player profile decides whose mistakes are shown.
                            ws.mark_dirty_or_refresh(cx);
                        });
                    }
                    if let Some(positions) = shell.workspaces.positions.clone() {
                        positions.update(cx, |ws, cx| ws.mark_dirty_or_refresh(cx));
                    }
                    shell.sync_window_title(window, cx);
                    shell.sync_menus(cx);
                    cx.notify();
                });
            })),
            Some(Rc::new(move |_, _, cx| {
                shell_on_close.update(cx, |shell, _| {
                    shell.active_settings_view = None;
                });
            })),
        );
        cx.subscribe(&view, |shell, _, update: &EngineSettingsUpdated, cx| {
            if let Some(available) = update.gnubg_available {
                shell.set_gnubg_availability(available, cx);
            }
            if let Some(analysis) = &shell.workspaces.analysis {
                let jobs = analysis.read(cx).job_controller.clone();
                jobs.update(cx, |state, cx| state.refresh_engines(false, cx));
            }
        })
        .detach();
        self.active_settings_view = Some(view);
        cx.notify();
    }

    fn set_play_defaults(&mut self, defaults: SavedPlayDefaults, cx: &mut Context<Self>) {
        if self
            .play_defaults
            .is_none_or(|saved| defaults.revision >= saved.revision)
        {
            self.play_defaults = Some(defaults);
            if let Some(play) = &self.workspaces.play {
                play.update(cx, |ws, cx| ws.set_play_defaults(defaults, cx));
            }
        }
    }

    /// Opens the Settings modal at the default `General` category.
    pub fn open_settings_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_modal_at(SettingsCategory::General, window, cx);
    }

    /// Handles a dropped batch of match files on the Home screen by routing
    /// accepted files straight into [`LibraryWorkspace::import_paths`].
    pub fn handle_dropped_matches(
        &mut self,
        batch: DroppedMatchBatch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.awaiting_startup_profile {
            return;
        }
        if batch.accepted.is_empty() {
            let skipped = (batch.skipped_unsupported + batch.ignored_hidden) as i64;
            let locale = current_locale(cx);
            self.push_notice(
                AppNotice {
                    id: "drop-empty".into(),
                    kind: BannerKind::Warning,
                    title: None,
                    message: SharedString::from(I18n::format(
                        locale,
                        "library",
                        "importSkipped",
                        &[("count", Param::from(skipped))],
                    ))
                    .into(),
                    dismissible: true,
                },
                cx,
            );
            return;
        }
        let count = batch.accepted.len();
        self.last_dropped_files = batch
            .accepted
            .iter()
            .map(|file| file.path.clone())
            .collect();
        self.select_workspace(WorkspaceId::Library, window, cx);
        if let Some(library) = self.workspaces.library.clone() {
            library.update(cx, |ws, cx| ws.start_import_batch(batch, cx));
        }
        self.push_notice(
            AppNotice {
                id: "drop-queued".into(),
                kind: BannerKind::Success,
                title: None,
                message: SharedString::from(format!(
                    "{} ({count})",
                    I18n::t(current_locale(cx), "app", "app.importPlain")
                ))
                .into(),
                dismissible: true,
            },
            cx,
        );
    }

    /// Whether the Analysis workspace shows a match, in whichever view is active.
    fn analysis_shows_match(&self, cx: &App) -> bool {
        self.workspaces
            .analysis
            .as_ref()
            .is_some_and(|analysis| analysis.read(cx).shows_match())
    }

    pub(crate) fn can_rollout_cube(&self, cx: &App) -> bool {
        self.workspaces
            .analysis
            .as_ref()
            .is_some_and(|ws| ws.read(cx).can_rollout_cube())
    }

    fn current_export_match<'a>(
        &'a self,
        cx: &'a App,
    ) -> Option<&'a neondojo::model::MatchSummary> {
        if self.view != AppView::Workspace(WorkspaceId::Analysis) {
            return None;
        }
        self.workspaces
            .analysis
            .as_ref()?
            .read(cx)
            .exportable_match()
    }

    fn export_current_match(&self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let Some(m) = self.current_export_match(cx) else {
            return;
        };
        let matches = vec![(m.id, m.filename.clone())];
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let shell = cx.entity();
        crate::ui::match_export::open_match_export(matches, facade, window, cx, move |path, cx| {
            shell.update(cx, |shell, cx| {
                shell.push_notice(
                    AppNotice {
                        id: "current-match-export".into(),
                        kind: BannerKind::Success,
                        title: None,
                        message: SharedString::from(format!(
                            "{}: {}",
                            I18n::t(current_locale(cx), "library", "export"),
                            path.display()
                        ))
                        .into(),
                        dismissible: true,
                    },
                    cx,
                )
            });
        });
    }

    fn menu_state(&self, cx: &App) -> MenuState {
        let theme = cx.try_global::<NeonTheme>().copied();
        MenuState {
            locale: current_locale(cx),
            active_profile_name: self.profile.name.clone(),
            profile_modified: self.profile.modified,
            palette: theme.map(|t| t.palette_id).unwrap_or_default(),
            mode: theme.map(|t| t.mode).unwrap_or_default(),
            active_workspace_index: match self.view {
                AppView::Home => None,
                AppView::Workspace(id) => Some(id.index()),
            },
            has_open_match: self.analysis_shows_match(cx),
            can_rollout_cube: self.can_rollout_cube(cx),
            can_export_current_match: self.current_export_match(cx).is_some(),
        }
    }

    fn sync_menus(&self, cx: &mut App) {
        let state = self.menu_state(cx);
        install_app_menus(cx, &state);
    }

    fn open_about_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.awaiting_startup_profile {
            return;
        }
        open_about_modal_dialog(cx.weak_entity(), &self.version, true, window, cx);
    }

    pub(crate) fn active_analysis_jobs(&self) -> usize {
        self.active_jobs
    }

    /// Builds a privacy-safe diagnostics snapshot summarizing storage mode/health,
    /// engine build/versions, active job/session IDs, and the last `DomainError`
    /// kind/code while excluding match/player/note payloads and redacting URIs.
    pub fn build_diagnostics_snapshot(&self, cx: &App) -> DiagnosticsSnapshot {
        let health_label = |h: EngineHealth| match h {
            EngineHealth::Ready => "Ready",
            EngineHealth::Busy => "Checking",
            EngineHealth::Warning => "Warning",
            EngineHealth::Unavailable => "Unavailable",
        };
        DiagnosticsSnapshot::capture(
            cx,
            &self.version,
            self.active_analysis_jobs(),
            DiagnosticEngines {
                gnubg: EngineDiagnostics {
                    available: self.engine_status.gnubg_health == EngineHealth::Ready,
                    status: health_label(self.engine_status.gnubg_health).into(),
                    version: self.engine_versions.0.clone(),
                    fork_url: None,
                },
                neongammon: EngineDiagnostics {
                    available: self.engine_status.neongammon_health == EngineHealth::Ready,
                    status: health_label(self.engine_status.neongammon_health).into(),
                    version: self.engine_versions.1.clone(),
                    fork_url: None,
                },
                tachiai: self.listed_engines[0].clone(),
                puretd: self.listed_engines[1].clone(),
            },
        )
    }

    /// Opens the dedicated privacy-safe Diagnostics modal sheet (`Help -> Diagnostics`),
    /// distinct from `About NeonDojo`.
    pub fn open_diagnostics_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.awaiting_startup_profile {
            return;
        }
        self.set_open_popover(None, cx);
        let snapshot = self.build_diagnostics_snapshot(cx);
        let snapshot_for_body = snapshot.clone();
        let snapshot_for_copy = snapshot;
        let shell_for_versions = cx.entity();
        let copied_state = cx.new(|_| false);
        let copied_for_footer = copied_state.clone();
        let config = ModalConfig::new(AppNoticeText::localized("app", "menu.diagnostics"))
            .size(ModalSize::Wide);

        open_modal_dialog(
            window,
            cx,
            config,
            move |_, cx| {
                use gpui_kit::StatefulInteractiveElement;
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let report = snapshot_for_body.format_report(locale);
                div()
                    .id("diagnostics-modal-body")
                    .test_support()
                    .v_flex()
                    .gap(px(12.0))
                    .child(div().text_body().text_color(p.muted).child(I18n::t(
                        locale,
                        "version-info",
                        "diagnosticsSummary",
                    )))
                    .child(
                        div()
                            .id("diagnostics-report-text")
                            .test_support()
                            .v_flex()
                            .gap(px(4.0))
                            .max_h(px(360.0))
                            .overflow_y_scroll()
                            .p(px(12.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.surface_alt)
                            .mono_font()
                            .text_meta()
                            .text_color(p.text)
                            .children(report.lines().map(|line| div().child(line.to_string()))),
                    )
                    .into_any_element()
            },
            Some(move |_: &mut Window, cx: &mut App| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let copy_snap = snapshot_for_copy.clone();
                let shell_versions = shell_for_versions.clone();
                let copied = *copied_for_footer.read(cx);
                let copied_on_click = copied_for_footer.clone();
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        ActionButton::new("diagnostics-copy-btn")
                            .icon(if copied {
                                ActionIconName::Confirm
                            } else {
                                ActionIconName::Copy
                            })
                            .label(I18n::t(
                                locale,
                                "version-info",
                                if copied { "copied" } else { "copy" },
                            ))
                            .active(copied)
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                let text = copy_snap.format_report(current_locale(cx));
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                                copied_on_click.update(cx, |flag, cx| {
                                    *flag = true;
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        ActionButton::new("diagnostics-open-versions-btn")
                            .icon(ActionIconName::Open)
                            .label(I18n::t(locale, "version-info", "openVersions"))
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                shell_versions.update(cx, |shell, cx| {
                                    shell.open_about_modal(window, cx);
                                });
                            }),
                    )
                    .child(
                        ActionButton::new("diagnostics-close-btn")
                            .label(I18n::t(locale, "settings", "done"))
                            .primary()
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .into_any_element()
            }),
            None,
        );
    }

    /// Returns the most recently opened `⌘K` Command Palette entity (for headless tests).
    pub fn active_command_palette(&self) -> Option<&Entity<CommandPaletteView>> {
        self.active_command_palette.as_ref()
    }

    pub(crate) fn clear_active_command_palette(&mut self) {
        self.active_command_palette = None;
    }

    /// Opens the `⌘K` Command Palette modal dialog.
    pub fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_open_popover(None, cx);
        if self.awaiting_startup_profile
            || self.settings_modal_busy.is_busy_cx(cx)
            || window.has_active_dialog(cx)
        {
            return;
        }
        let active_workspace = match self.view {
            AppView::Home => None,
            AppView::Workspace(id) => Some(id),
        };
        let palette = open_command_palette_dialog(
            cx.entity(),
            active_workspace,
            self.analysis_shows_match(cx),
            window,
            cx,
        );
        self.active_command_palette = Some(palette);
        cx.notify();
    }

    /// Focuses the primary search input of the currently active workspace (`⌘F`).
    /// Keep in step with [`WorkspaceId::has_search`].
    pub fn focus_active_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.view {
            AppView::Workspace(WorkspaceId::Library) => {
                if let Some(lib) = self.workspaces.library.clone() {
                    lib.update(cx, |ws, cx| ws.focus_search(window, cx));
                }
            }
            AppView::Workspace(WorkspaceId::Positions) => {
                if let Some(pos) = self.workspaces.positions.clone() {
                    pos.update(cx, |ws, cx| ws.focus_search(window, cx));
                }
            }
            AppView::Workspace(WorkspaceId::Players) => {
                if let Some(players) = self.workspaces.players.clone() {
                    players.update(cx, |ws, cx| ws.focus_search(window, cx));
                }
            }
            AppView::Workspace(WorkspaceId::Study) => {
                if let Some(study) = self.workspaces.study.clone() {
                    study.update(cx, |ws, cx| ws.focus_search(window, cx));
                }
            }
            _ => {}
        }
    }

    /// Executes a command selected from the `⌘K` Command Palette.
    pub(crate) fn execute_palette_command(
        &mut self,
        command: PaletteCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_command_palette = None;
        match command {
            PaletteCommand::GoHome => self.go_home_and_restore_focus(window, cx),
            PaletteCommand::Workspace(id) => self.select_workspace(id, window, cx),
            PaletteCommand::OpenSettings => self.open_settings_modal(window, cx),
            PaletteCommand::ImportMatchFiles => self.prompt_import_paths(false, window, cx),
            PaletteCommand::ImportMatchFolder => self.prompt_import_paths(true, window, cx),
            PaletteCommand::NewPlayMatch => {
                self.select_workspace(WorkspaceId::Play, window, cx);
                if let Some(play) = self.workspaces.play.clone() {
                    play.update(cx, |ws, cx| ws.open_new_match_setup(window, cx));
                }
            }
            PaletteCommand::OpenDatabaseBackup => {
                self.handle_workspace_event(
                    WorkspaceEvent::OpenExtrasTool {
                        tool: "backup".into(),
                    },
                    window,
                    cx,
                );
            }
            PaletteCommand::OpenLibraryFile => self.open_library_file_dialog(window, cx),
            PaletteCommand::FocusSearch => self.focus_active_search(window, cx),
            PaletteCommand::SetPalette(palette_id) => {
                let mode = cx
                    .try_global::<NeonTheme>()
                    .map(|t| t.mode)
                    .unwrap_or_default();
                self.apply_appearance(palette_id, mode, window, cx);
            }
            PaletteCommand::SetMode(mode) => {
                let palette = cx
                    .try_global::<NeonTheme>()
                    .map(|t| t.palette_id)
                    .unwrap_or_default();
                self.apply_appearance(palette, mode, window, cx);
            }
            PaletteCommand::AnalyzeGame
            | PaletteCommand::AnalyzeMatch
            | PaletteCommand::PrevPosition
            | PaletteCommand::NextPosition
            | PaletteCommand::PrevError
            | PaletteCommand::NextError
            | PaletteCommand::ToggleDiceEquity
            | PaletteCommand::RolloutChecker
            | PaletteCommand::RolloutCube
            | PaletteCommand::CopyPositionId => {
                if !self.analysis_shows_match(cx) {
                    return;
                }
                if self.view != AppView::Workspace(WorkspaceId::Analysis) {
                    self.select_workspace(WorkspaceId::Analysis, window, cx);
                }
                if let Some(analysis) = self.workspaces.analysis.clone() {
                    analysis.update(cx, |ws, cx| match command {
                        PaletteCommand::AnalyzeGame => ws.on_analyze_game(&AnalyzeGame, window, cx),
                        PaletteCommand::AnalyzeMatch => {
                            ws.on_analyze_match(&AnalyzeMatch, window, cx)
                        }
                        PaletteCommand::PrevPosition => {
                            ws.on_prev_position(&PrevPosition, window, cx)
                        }
                        PaletteCommand::NextPosition => {
                            ws.on_next_position(&NextPosition, window, cx)
                        }
                        PaletteCommand::PrevError => ws.on_prev_error(&PrevError, window, cx),
                        PaletteCommand::NextError => ws.on_next_error(&NextError, window, cx),
                        PaletteCommand::ToggleDiceEquity => {
                            ws.on_toggle_dice_equity(&ToggleDiceEquity, window, cx)
                        }
                        PaletteCommand::RolloutChecker => {
                            ws.on_rollout_checker(&RolloutChecker, window, cx)
                        }
                        PaletteCommand::RolloutCube => ws.on_rollout_cube(&RolloutCube, window, cx),
                        PaletteCommand::CopyPositionId => {
                            ws.on_copy_position_id(&CopyPositionId, window, cx)
                        }
                        _ => {}
                    });
                }
            }
            PaletteCommand::ResetPaneWidths => {
                if self.view == AppView::Workspace(WorkspaceId::Study)
                    && let Some(study) = self.workspaces.study.clone()
                {
                    study.update(cx, |ws, cx| ws.reset_pane_widths(cx));
                } else if self.view == AppView::Workspace(WorkspaceId::Positions)
                    && let Some(positions) = self.workspaces.positions.clone()
                {
                    positions.update(cx, |ws, cx| ws.reset_preview_width(cx));
                } else if self.view == AppView::Workspace(WorkspaceId::Library)
                    && let Some(library) = self.workspaces.library.clone()
                {
                    library.update(cx, |ws, cx| ws.reset_pane_widths(cx));
                } else if self.view == AppView::Workspace(WorkspaceId::Analysis)
                    && let Some(analysis) = self.workspaces.analysis.clone()
                {
                    analysis.update(cx, |ws, cx| {
                        ws.on_reset_pane_widths(&ResetPaneWidths, window, cx)
                    });
                }
            }
            PaletteCommand::PositionsSubView(sub_view) => {
                self.select_workspace(WorkspaceId::Positions, window, cx);
                if let Some(positions) = self.workspaces.positions.clone() {
                    positions.update(cx, |ws, cx| ws.select_sub_view(sub_view, cx));
                }
            }
            PaletteCommand::PositionsNewPosition => {
                self.select_workspace(WorkspaceId::Positions, window, cx);
                if let Some(positions) = self.workspaces.positions.clone() {
                    positions.update(cx, |ws, cx| ws.open_new_position_editor(window, cx));
                }
            }
            PaletteCommand::PositionsRefresh => {
                self.forward_positions_action(window, cx, |ws, _, cx| {
                    ws.mark_dirty_or_refresh(cx);
                });
            }
            PaletteCommand::LibraryRefresh => {
                self.forward_library_action(window, cx, |ws, _, cx| {
                    ws.refresh_from_shortcut(cx);
                });
            }
            PaletteCommand::LibraryToggleInspector => {
                self.forward_library_action(window, cx, |ws, _, cx| {
                    ws.toggle_inspector(cx);
                });
            }
            PaletteCommand::PlayersTab(tab) => {
                self.select_workspace(WorkspaceId::Players, window, cx);
                if let Some(players) = self.workspaces.players.clone() {
                    players.update(cx, |ws, cx| ws.set_detail_tab(tab.into(), cx));
                }
            }
            PaletteCommand::PlayersNavigateBack => {
                self.forward_players_action(window, cx, |ws, window, cx| {
                    ws.navigate_back(window, cx);
                });
            }
            PaletteCommand::PlayersNavigateForward => {
                self.forward_players_action(window, cx, |ws, window, cx| {
                    ws.navigate_forward(window, cx);
                });
            }
            PaletteCommand::PlayersRefresh => {
                self.forward_players_action(window, cx, |ws, _, cx| {
                    ws.mark_dirty_or_refresh(cx);
                });
            }
        }
    }

    fn forward_positions_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut PositionsWorkspace, &mut Window, &mut Context<PositionsWorkspace>),
    ) {
        if self.view != AppView::Workspace(WorkspaceId::Positions) || window.has_active_dialog(cx) {
            return;
        }
        if let Some(positions) = self.workspaces.positions.clone() {
            positions.update(cx, |ws, cx| action(ws, window, cx));
        }
    }

    fn forward_library_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut LibraryWorkspace, &mut Window, &mut Context<LibraryWorkspace>),
    ) {
        if self.view != AppView::Workspace(WorkspaceId::Library) || window.has_active_dialog(cx) {
            return;
        }
        if let Some(library) = self.workspaces.library.clone() {
            library.update(cx, |ws, cx| action(ws, window, cx));
        }
    }

    fn forward_players_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut PlayersWorkspace, &mut Window, &mut Context<PlayersWorkspace>),
    ) {
        if self.view != AppView::Workspace(WorkspaceId::Players) || window.has_active_dialog(cx) {
            return;
        }
        if let Some(players) = self.workspaces.players.clone() {
            players.update(cx, |ws, cx| action(ws, window, cx));
        }
    }

    fn forward_analysis_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut AnalysisWorkspace, &mut Window, &mut Context<AnalysisWorkspace>),
    ) {
        if self.view != AppView::Workspace(WorkspaceId::Analysis) || window.has_active_dialog(cx) {
            return;
        }
        if let Some(analysis) = self.workspaces.analysis.clone() {
            analysis.update(cx, |ws, cx| action(ws, window, cx));
        }
    }

    fn sync_header_chrome(&self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let header_state = ShellHeaderState {
            view: self.view,
            profile: self.profile.clone(),
            open_popover: self.open_popover,
            locale,
            palette_id: p.id,
            mode: p.mode,
        };
        self.header_view
            .update(cx, |header, cx| header.sync(header_state, cx));
    }

    fn sync_footer_chrome(&self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let footer_state = ShellFooterState {
            engine_status: self.engine_status.clone(),
            active_jobs: self.active_jobs,
            release: SharedString::from(self.version.release),
            locale,
            palette_id: p.id,
            mode: p.mode,
        };
        self.footer_view
            .update(cx, |footer, cx| footer.sync(footer_state, cx));
    }

    fn resume_analysis(
        &mut self,
        selection: crate::local_state::WorkspaceSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A newly mounted Analysis restores this selection in its constructor.
        let mounted = self.workspaces.analysis.clone();
        self.has_open_match = true;
        self.select_workspace(WorkspaceId::Analysis, window, cx);
        if let Some(analysis) = mounted {
            analysis.update(cx, |ws, cx| {
                ws.open_match(
                    selection.match_id,
                    Some(selection.game_no),
                    selection.position_id,
                    selection.decision_no,
                    window,
                    cx,
                )
            });
        }
    }

    fn render_home(&self, p: NeonPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let selection = cx
            .try_global::<LocalUiState>()
            .and_then(|state| state.workspace_selection);
        let connecting = cx.try_global::<DesktopAppContext>().is_some_and(|ctx| {
            ctx.connection.is_connecting() || ctx.connection.failure().is_some()
        });
        let shell_browse = cx.entity();
        let shell_resume = cx.entity();
        let shell_drop = cx.entity();
        let shell_play = cx.entity();
        let shell_analysis = cx.entity();
        let shell_study = cx.entity();
        let shell_library = cx.entity();
        let shell_settings = cx.entity();

        div()
            .id("home-screen")
            .test_support()
            .v_flex()
            .flex_1()
            .size_full()
            .items_center()
            .p(px(28.0))
            .child(
                div()
                    .v_flex()
                    .w_full()
                    .max_w(px(1160.0))
                    .gap(px(20.0))
                    .child(
                        div()
                            .v_flex()
                            .gap(px(4.0))
                            .child(div().text_page().text_color(p.text).child(I18n::t(
                                locale,
                                "workspace",
                                "welcomeTitle",
                            )))
                            .child(div().text_body().text_color(p.muted).child(I18n::t(
                                locale,
                                "workspace",
                                "welcomeDescription",
                            ))),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_start()
                            .gap(px(20.0))
                            .w_full()
                            .child(
                                div().v_flex().flex_1().min_w(px(0.0)).child(
                                    MatchDropZone::new("home-match-drop-zone")
                                        .subtitle(I18n::t(locale, "app", "app.importPlain"))
                                        .palette(p)
                                        .on_browse(move |_, window, cx| {
                                            shell_browse.update(cx, |shell, cx| {
                                                shell.prompt_import_paths(false, window, cx)
                                            });
                                        })
                                        .on_drop_batch(move |batch, window, cx| {
                                            shell_drop.update(cx, |shell, cx| {
                                                shell.handle_dropped_matches(batch, window, cx);
                                            });
                                        }),
                                ),
                            )
                            .child(
                                div()
                                    .v_flex()
                                    .w(px(320.0))
                                    .flex_shrink_0()
                                    .gap(px(12.0))
                                    .p(px(18.0))
                                    .rounded(px(10.0))
                                    .border_1()
                                    .border_color(p.border)
                                    .bg(p.surface)
                                    .child(div().text_panel().text_color(p.text).child(I18n::t(
                                        locale,
                                        "workspace",
                                        "quickStart",
                                    )))
                                    .when_some(selection, |card, sel| {
                                        let label = sel.ply.map_or_else(
                                            || {
                                                I18n::t(locale, "workspace", "resumeAnalysis")
                                                    .to_owned()
                                            },
                                            |ply| {
                                                I18n::format(
                                                    locale,
                                                    "workspace",
                                                    "resumeMove",
                                                    &[
                                                        (
                                                            "game",
                                                            Param::from(i64::from(sel.game_no)),
                                                        ),
                                                        ("move", Param::from(i64::from(ply))),
                                                    ],
                                                )
                                            },
                                        );
                                        card.child(
                                            ActionButton::new("home-resume-analysis")
                                                .icon(ActionIconName::Analysis)
                                                .label(label)
                                                .primary()
                                                .disabled(connecting)
                                                .palette(p)
                                                .on_click(move |_, window, cx| {
                                                    shell_resume.update(cx, |shell, cx| {
                                                        shell.resume_analysis(sel, window, cx);
                                                    });
                                                }),
                                        )
                                    })
                                    .child(
                                        ActionButton::new("home-quick-play")
                                            .icon(ActionIconName::Play)
                                            .label(I18n::t(locale, "workspace", "playComputer"))
                                            .shortcut("Cmd+1")
                                            .when(selection.is_none(), |button| button.primary())
                                            .palette(p)
                                            .on_click(move |_, window, cx| {
                                                shell_play.update(cx, |s, cx| {
                                                    s.select_workspace(
                                                        WorkspaceId::Play,
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }),
                                    )
                                    .child(
                                        ActionButton::new("home-quick-analysis")
                                            .icon(ActionIconName::Analysis)
                                            .label(I18n::t(locale, "workspace", "analysis"))
                                            .shortcut("Cmd+2")
                                            .palette(p)
                                            .on_click(move |_, window, cx| {
                                                shell_analysis.update(cx, |s, cx| {
                                                    s.select_workspace(
                                                        WorkspaceId::Analysis,
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }),
                                    )
                                    .child(
                                        ActionButton::new("home-quick-study")
                                            .icon(ActionIconName::Cards)
                                            .label(I18n::t(locale, "workspace", "cards"))
                                            .shortcut("Cmd+3")
                                            .palette(p)
                                            .on_click(move |_, window, cx| {
                                                shell_study.update(cx, |s, cx| {
                                                    s.select_workspace(
                                                        WorkspaceId::Study,
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }),
                                    )
                                    .child(
                                        ActionButton::new("home-quick-library")
                                            .icon(ActionIconName::Database)
                                            .label(I18n::t(locale, "workspace", "openMatch"))
                                            .shortcut("Cmd+5")
                                            .palette(p)
                                            .on_click(move |_, window, cx| {
                                                shell_library.update(cx, |s, cx| {
                                                    s.select_workspace(
                                                        WorkspaceId::Library,
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }),
                                    )
                                    .child(
                                        ActionButton::new("home-quick-settings")
                                            .icon(ActionIconName::Settings)
                                            .label(I18n::t(locale, "workspace", "settings"))
                                            .shortcut("Cmd+,")
                                            .palette(p)
                                            .on_click(move |_, window, cx| {
                                                shell_settings.update(cx, |s, cx| {
                                                    s.open_settings_modal(window, cx);
                                                });
                                            }),
                                    ),
                            ),
                    ),
            )
    }
}

/// Fixed-height header chrome cached via `Entity::cached` under `gpui-fast`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ShellHeaderState {
    view: AppView,
    profile: ProfileHeaderSummary,
    open_popover: Option<HeaderPopover>,
    locale: Locale,
    palette_id: NeonPaletteId,
    mode: ResolvedMode,
}

struct ShellHeaderView {
    shell: WeakEntity<AppShell>,
    state: ShellHeaderState,
}

impl ShellHeaderView {
    fn new(shell: WeakEntity<AppShell>, state: ShellHeaderState, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<LocaleGlobal>(|this, cx| {
            let locale = current_locale(cx);
            if this.state.locale != locale {
                this.state.locale = locale;
                cx.notify();
            }
        })
        .detach();
        cx.observe_global::<NeonTheme>(|this, cx| {
            let p = NeonTheme::current_palette(cx);
            if this.state.palette_id != p.id || this.state.mode != p.mode {
                this.state.palette_id = p.id;
                this.state.mode = p.mode;
                cx.notify();
            }
        })
        .detach();
        Self { shell, state }
    }

    fn sync(&mut self, next: ShellHeaderState, cx: &mut Context<Self>) {
        if self.state != next {
            self.state = next;
            cx.notify();
        }
    }
}

impl Render for ShellHeaderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = self.state.locale;
        let p = NeonTheme::current_palette(cx);
        let active_ws_id = match self.state.view {
            AppView::Home => None,
            AppView::Workspace(id) => Some(SharedString::from(id.id())),
        };

        let nav_items: Vec<TextNavItem> = WorkspaceId::ALL
            .iter()
            .map(|&ws| {
                let label = ws.localized_label(locale);
                TextNavItem::new(ws.id(), label)
                    .element_id(ws.tab_element_id())
                    .tooltip(format!("{label} ({})", ws.shortcut_label()))
            })
            .collect();

        let shell_for_nav = self.shell.clone();
        let workspace_nav = TextNavBar::new("header-workspace-nav", nav_items)
            .active(active_ws_id)
            .density(TextNavDensity::Header)
            .palette(p)
            .on_select(move |id, window, cx| {
                if let Some(ws) = WorkspaceId::from_id(id) {
                    let _ = shell_for_nav
                        .update(cx, |shell, cx| shell.select_workspace(ws, window, cx));
                }
            });

        let help_open = self.state.open_popover == Some(HeaderPopover::Help);
        let profile_open = self.state.open_popover == Some(HeaderPopover::Profile);
        let profile_label = if self.state.profile.modified {
            format!(
                "{} · {}",
                self.state.profile.name,
                I18n::t(locale, "profile", "modified")
            )
        } else {
            self.state.profile.name.to_string()
        };

        let shell_for_home = self.shell.clone();
        let shell_for_settings = self.shell.clone();
        let shell_for_help = self.shell.clone();
        let shell_for_profile = self.shell.clone();

        let home_focus = window
            .use_keyed_state("header-brand-home-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let profile_focus = window
            .use_keyed_state("header-profile-selector-focus", cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone();

        div()
            .id("app-header")
            .test_support()
            .relative()
            .size_full()
            .h_flex()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .px(px(16.0))
            .py(px(6.0))
            .bg(p.header_bg())
            .border_b_1()
            .border_color(p.border)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(20.0))
                    .child(
                        gpui_kit::base::Button::new("header-brand-home")
                            .tab_stop(true)
                            .track_focus(&home_focus)
                            .accessibility_label(SharedString::from(format!(
                                "NeonDojo · {}",
                                I18n::t(locale, "workspace", "welcomeTitle")
                            )))
                            .h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(4.0))
                            .py(px(4.0))
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(gpui_kit::hsla(0.0, 0.0, 0.0, 0.0))
                            .focus_visible(move |s| s.border_2().border_color(p.accent))
                            .cursor_pointer()
                            .on_click(move |_, window, cx| {
                                let _ = shell_for_home.update(cx, |shell, cx| {
                                    shell.go_home_and_restore_focus(window, cx)
                                });
                            })
                            .child(brand_logo(22.0))
                            .child(
                                div()
                                    .text_panel()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child("NeonDojo"),
                            ),
                    )
                    .child(workspace_nav),
            )
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child({
                        let shell_help_open = shell_for_help.clone();
                        let shell_help_guide = shell_for_help.clone();
                        let shell_help_ng = shell_for_help.clone();
                        let shell_help_diag = shell_for_help;
                        Popover::new("header-help-popover-anchor")
                            .anchor(Anchor::TopRight)
                            .open(help_open)
                            .on_open_change(move |open, _, cx| {
                                let next = (*open).then_some(HeaderPopover::Help);
                                let _ = shell_help_open.update(cx, |shell, cx| {
                                    shell.set_open_popover(next, cx);
                                });
                            })
                            .trigger(
                                ActionButton::new("header-help-button")
                                    .icon(ActionIconName::Help)
                                    .label(I18n::t(locale, "app", "app.help"))
                                    .variant(ActionButtonVariant::Ghost)
                                    .active(help_open)
                                    .palette(p),
                            )
                            .appearance(false)
                            .content(move |_, _, _| {
                                let shell_guide = shell_help_guide.clone();
                                let shell_ng = shell_help_ng.clone();
                                let shell_diag = shell_help_diag.clone();
                                div()
                                    .id("header-help-popover")
                                    .test_support()
                                    .w(px(240.0))
                                    .v_flex()
                                    .gap(px(4.0))
                                    .p(px(6.0))
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(p.border)
                                    .bg(p.surface)
                                    .child(
                                        ActionButton::new("help-user-guide")
                                            .icon(ActionIconName::Link)
                                            .label(format!(
                                                "{} ↗",
                                                I18n::t(locale, "app", "app.neondojoManual")
                                            ))
                                            .variant(ActionButtonVariant::Ghost)
                                            .palette(p)
                                            .on_click(move |_, _, cx| {
                                                cx.open_url(USER_GUIDE_URL);
                                                let _ = shell_guide.update(cx, |s, cx| {
                                                    s.set_open_popover(None, cx);
                                                });
                                            }),
                                    )
                                    .child(
                                        ActionButton::new("help-neongammon-manual")
                                            .icon(ActionIconName::Link)
                                            .label(format!(
                                                "{} ↗",
                                                I18n::t(locale, "app", "app.neongammonManual")
                                            ))
                                            .variant(ActionButtonVariant::Ghost)
                                            .palette(p)
                                            .on_click(move |_, _, cx| {
                                                cx.open_url(NEONGAMMON_MANUAL_URL);
                                                let _ = shell_ng.update(cx, |s, cx| {
                                                    s.set_open_popover(None, cx);
                                                });
                                            }),
                                    )
                                    .child(
                                        ActionButton::new("help-diagnostics")
                                            .icon(ActionIconName::Help)
                                            .label(I18n::t(locale, "app", "menu.diagnostics"))
                                            .variant(ActionButtonVariant::Ghost)
                                            .palette(p)
                                            .on_click(move |_, window, cx| {
                                                let _ = shell_diag.update(cx, |s, cx| {
                                                    s.open_diagnostics_modal(window, cx);
                                                });
                                            }),
                                    )
                            })
                    })
                    .child({
                        let shell_profile_open = shell_for_profile.clone();
                        let shell_profile_manage = shell_for_profile;
                        let profile_summary = self.state.profile.clone();
                        Popover::new("header-profile-popover-anchor")
                            .anchor(Anchor::TopRight)
                            .open(profile_open)
                            .on_open_change(move |open, _, cx| {
                                let next = (*open).then_some(HeaderPopover::Profile);
                                let _ = shell_profile_open.update(cx, |shell, cx| {
                                    shell.set_open_popover(next, cx);
                                });
                            })
                            .trigger(
                                gpui_kit::base::Button::new("header-profile-selector")
                                    .tab_stop(true)
                                    .selected(profile_open)
                                    .track_focus(&profile_focus)
                                    .accessibility_label(SharedString::from(format!(
                                        "{}: {profile_label}",
                                        I18n::t(locale, "profile", "activeProfile")
                                    )))
                                    .h_flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .min_h(px(32.0))
                                    .rounded(px(6.0))
                                    .border_1()
                                    .border_color(if profile_open {
                                        p.accent
                                    } else {
                                        p.control_border
                                    })
                                    .bg(if profile_open { p.selected } else { p.surface })
                                    .text_label()
                                    .text_color(p.text)
                                    .focus_visible(move |s| s.border_2().border_color(p.accent))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.selected))
                                    .child(profile_label)
                                    .when(self.state.profile.warning_count > 0, |this| {
                                        this.child(
                                            div()
                                                .text_meta()
                                                .tabular_nums()
                                                .px(px(5.0))
                                                .py(px(1.0))
                                                .rounded(px(4.0))
                                                .bg(p.warning_bg)
                                                .text_color(p.warning_text)
                                                .child(
                                                    self.state.profile.warning_count.to_string(),
                                                ),
                                        )
                                    }),
                            )
                            .appearance(false)
                            .content(move |_, _, _| {
                                let shell_manage = shell_profile_manage.clone();
                                let active_name = profile_summary.name.clone();
                                let extra_profiles: Vec<SharedString> = profile_summary
                                    .profiles
                                    .iter()
                                    .filter(|name| *name != &active_name)
                                    .cloned()
                                    .collect();
                                let warnings = profile_summary.initialization_warnings.clone();
                                div()
                                    .id("header-profile-popover")
                                    .test_support()
                                    .w(px(260.0))
                                    .v_flex()
                                    .gap(px(6.0))
                                    .p(px(10.0))
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(p.border)
                                    .bg(p.surface)
                                    .child(div().text_meta().text_color(p.muted).child(I18n::t(
                                        locale,
                                        "profile",
                                        "activeProfile",
                                    )))
                                    .child(div().text_panel().text_color(p.text).child(active_name))
                                    .when(!extra_profiles.is_empty(), |this| {
                                        this.child(
                                            div()
                                                .v_flex()
                                                .gap(px(2.0))
                                                .pt(px(4.0))
                                                .border_t_1()
                                                .border_color(p.border)
                                                .children(extra_profiles.into_iter().map(|name| {
                                                    div()
                                                        .text_label()
                                                        .text_color(p.muted)
                                                        .child(name)
                                                })),
                                        )
                                    })
                                    .when(!warnings.is_empty(), |this| {
                                        this.child(
                                            div()
                                                .v_flex()
                                                .gap(px(4.0))
                                                .p(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(p.warning_bg)
                                                .text_color(p.warning_text)
                                                .children(
                                                    warnings
                                                        .into_iter()
                                                        .map(|msg| div().text_meta().child(msg)),
                                                ),
                                        )
                                    })
                                    .child(
                                        ActionButton::new("profile-open-settings")
                                            .icon(ActionIconName::Settings)
                                            .label(I18n::t(locale, "profile", "manage"))
                                            .palette(p)
                                            .on_click(move |_, window, cx| {
                                                let _ = shell_manage.update(cx, |s, cx| {
                                                    s.open_settings_modal_at(
                                                        SettingsCategory::Profiles,
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }),
                                    )
                            })
                    })
                    .child(
                        ActionButton::new("header-settings-button")
                            .icon(ActionIconName::Settings)
                            .tooltip(I18n::t(locale, "settings", "title"))
                            .shortcut("Cmd+,")
                            .variant(ActionButtonVariant::Ghost)
                            .compact()
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                let _ = shell_for_settings.update(cx, |shell, cx| {
                                    shell.open_settings_modal(window, cx);
                                });
                            }),
                    ),
            )
    }
}

/// Fixed-height footer status bar cached via `Entity::cached` under `gpui-fast`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ShellFooterState {
    engine_status: FooterEngineStatus,
    active_jobs: usize,
    release: SharedString,
    locale: Locale,
    palette_id: NeonPaletteId,
    mode: ResolvedMode,
}

struct ShellFooterView {
    shell: WeakEntity<AppShell>,
    state: ShellFooterState,
}

impl ShellFooterView {
    fn new(shell: WeakEntity<AppShell>, state: ShellFooterState, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<LocaleGlobal>(|this, cx| {
            let locale = current_locale(cx);
            if this.state.locale != locale {
                this.state.locale = locale;
                cx.notify();
            }
        })
        .detach();
        cx.observe_global::<NeonTheme>(|this, cx| {
            let p = NeonTheme::current_palette(cx);
            if this.state.palette_id != p.id || this.state.mode != p.mode {
                this.state.palette_id = p.id;
                this.state.mode = p.mode;
                cx.notify();
            }
        })
        .detach();
        Self { shell, state }
    }

    fn sync(&mut self, next: ShellFooterState, cx: &mut Context<Self>) {
        if self.state != next {
            self.state = next;
            cx.notify();
        }
    }
}

impl Render for ShellFooterView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = self.state.locale;
        let p = NeonTheme::current_palette(cx);
        let status = &self.state.engine_status;
        let engines = [
            ("gnubg", "GNUbg", status.gnubg_health),
            ("neongammon", "NeonGammon", status.neongammon_health),
            ("puretd", "PureTD", status.puretd_health),
            ("tachiai", "TachiAI", status.tachiai_health),
        ]
        .into_iter()
        .filter(|(_, _, health)| *health == EngineHealth::Ready);
        let palette_label = I18n::t(locale, "ui-appearance", p.id.as_str());
        let mode_label = I18n::t(
            locale,
            "ui-appearance",
            if p.mode.is_dark() { "dark" } else { "light" },
        );
        let appearance_label = format!("{palette_label} · {mode_label}");
        let active_jobs = self.state.active_jobs;
        let jobs_label = format!(
            "{} · {active_jobs}",
            I18n::t(locale, "analysis-catalog", "running")
        );
        let shell_appearance = self.shell.clone();
        let shell_jobs = self.shell.clone();

        let jobs_focus = window
            .use_keyed_state("footer-active-jobs-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let appearance_focus = window
            .use_keyed_state("footer-appearance-trigger-focus", cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone();
        let transparent = gpui_kit::hsla(0.0, 0.0, 0.0, 0.0);

        div().id("app-footer").test_support().size_full().child(
            StatusBar::new()
                .size_full()
                .gap(px(16.0))
                .px(px(16.0))
                .py(px(6.0))
                .bg(p.footer_bg())
                .border_color(p.border)
                .left(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(10.0))
                        .children(engines.map(|(id, name, health)| {
                            let label = FooterEngineStatus::engine_label(locale, name, health);
                            let focus = window
                                .use_keyed_state(
                                    SharedString::from(format!("footer-{id}-trigger-focus")),
                                    cx,
                                    |_, cx| cx.focus_handle(),
                                )
                                .read(cx)
                                .clone();
                            let shell = self.shell.clone();
                            gpui_kit::base::Button::new(SharedString::from(format!(
                                "footer-{id}-trigger"
                            )))
                            .tab_stop(true)
                            .track_focus(&focus)
                            .accessibility_label(label.clone())
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(transparent)
                            .focus_visible(move |s| s.border_2().border_color(p.accent))
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface_alt))
                            .on_click(move |_, window, cx| {
                                let _ = shell.update(cx, |s, cx| {
                                    s.open_settings_modal_at(SettingsCategory::Engines, window, cx);
                                });
                            })
                            .child(
                                EngineStatusDot::new(
                                    SharedString::from(format!("footer-{id}-status")),
                                    health,
                                    label,
                                )
                                .palette(p),
                            )
                        }))
                        .when(active_jobs > 0, |this| {
                            this.child(
                                gpui_kit::base::Button::new("footer-active-jobs")
                                    .tab_stop(true)
                                    .track_focus(&jobs_focus)
                                    .accessibility_label(SharedString::from(jobs_label.clone()))
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(transparent)
                                    .bg(p.selected)
                                    .text_micro()
                                    .tabular_nums()
                                    .text_color(p.accent)
                                    .focus_visible(move |s| s.border_2().border_color(p.accent))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.surface_alt))
                                    .on_click(move |_, window, cx| {
                                        let _ = shell_jobs.update(cx, |s, cx| {
                                            s.select_workspace(WorkspaceId::Analysis, window, cx);
                                        });
                                    })
                                    .child(jobs_label),
                            )
                        }),
                )
                .right(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(12.0))
                        .text_meta()
                        .tabular_nums()
                        .text_color(p.muted)
                        .child(
                            gpui_kit::base::Button::new("footer-appearance-trigger")
                                .tab_stop(true)
                                .track_focus(&appearance_focus)
                                .accessibility_label(SharedString::from(appearance_label.clone()))
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(transparent)
                                .focus_visible(move |s| s.border_2().border_color(p.accent))
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.surface_alt).text_color(p.text))
                                .on_click(move |_, window, cx| {
                                    let _ = shell_appearance.update(cx, |s, cx| {
                                        s.open_settings_modal_at(
                                            SettingsCategory::Appearance,
                                            window,
                                            cx,
                                        );
                                    });
                                })
                                .child(appearance_label),
                        )
                        .child(format!("NeonDojo {}", self.state.release)),
                ),
        )
    }
}

impl Focusable for AppShell {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for AppShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.render_count += 1;
        }
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let shell_for_dismiss = cx.entity();
        let shell_for_db_retry = cx.entity();
        let active = match self.view {
            AppView::Home => None,
            AppView::Workspace(id) => Some(id),
        };
        let analysis_active =
            active == Some(WorkspaceId::Analysis) && self.analysis_shows_match(cx);
        let players_active = active == Some(WorkspaceId::Players);
        let positions_active = active == Some(WorkspaceId::Positions);
        let library_active = active == Some(WorkspaceId::Library);

        let db_failure = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| db_failure(ctx, locale));
        let bootstrap_problem = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.bootstrap.problem_message(locale));

        let notices_strip = if self.notices.is_empty() && self.recovered_notes.is_empty() {
            None
        } else {
            let mut list = div()
                .id("app-notices")
                .test_support()
                .v_flex()
                .gap(px(8.0))
                .px(px(16.0))
                .pt(px(10.0));
            for notice in &self.notices {
                let mut banner = StatusBanner::new(
                    SharedString::from(format!("app-notice-{}", notice.id)),
                    notice.kind,
                    notice.message.resolve(cx),
                )
                .palette(p);
                if let Some(title) = &notice.title {
                    banner = banner.title(title.resolve(cx));
                }
                if notice.dismissible {
                    let notice_id = notice.id.clone();
                    let shell_ref = shell_for_dismiss.clone();
                    banner = banner.on_dismiss(move |_, _, cx| {
                        shell_ref.update(cx, |s, cx| s.dismiss_notice(notice_id.as_ref(), cx));
                    });
                }
                list = list.child(banner);
            }
            if !self.recovered_notes.is_empty() {
                let shell = cx.entity();
                list = list.child(
                    StatusBanner::new(
                        "restore-recovered-notes",
                        BannerKind::Warning,
                        I18n::t(locale, "annotation", "recoveredNotes"),
                    )
                    .palette(p)
                    .on_retry(
                        I18n::t(locale, "annotation", "copyRecoveredNotes"),
                        move |_, _, cx| {
                            shell.update(cx, |shell, cx| shell.copy_recovered_notes(cx));
                        },
                    ),
                );
            }
            Some(list)
        };

        let content = if self.awaiting_startup_profile {
            div()
                .id("startup-profile-gate")
                .test_support()
                .flex_1()
                .size_full()
                .bg(p.canvas_bg())
                .into_any_element()
        } else {
            match self.view {
                AppView::Home => self.render_home(p, cx).into_any_element(),
                AppView::Workspace(id) => self
                    .workspaces
                    .render_workspace(id)
                    .unwrap_or_else(|| div().into_any_element()),
            }
        };

        div()
            .id("neondojo-app-shell")
            .test_support()
            .track_focus(&self.focus_handle)
            .key_context(CTX_APP)
            .v_flex()
            .size_full()
            .bg(p.canvas_bg())
            .text_color(p.text)
            .on_action(|_: &CloseWindow, window, cx| {
                exit_guard::request_close(window.window_handle(), cx);
            })
            .on_action(cx.listener(|this, _: &GoHome, window, cx| {
                if !window.has_active_dialog(cx) {
                    this.go_home_and_restore_focus(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SelectWorkspacePlay, window, cx| {
                if !window.has_active_dialog(cx) {
                    this.select_workspace(WorkspaceId::Play, window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &SelectWorkspaceAnalysis, window, cx| {
                    if !window.has_active_dialog(cx) {
                        this.select_workspace(WorkspaceId::Analysis, window, cx);
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &SelectWorkspaceStudy, window, cx| {
                if !window.has_active_dialog(cx) {
                    this.select_workspace(WorkspaceId::Study, window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &SelectWorkspacePositions, window, cx| {
                    if !window.has_active_dialog(cx) {
                        this.select_workspace(WorkspaceId::Positions, window, cx);
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &SelectWorkspaceLibrary, window, cx| {
                if !window.has_active_dialog(cx) {
                    this.select_workspace(WorkspaceId::Library, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SelectWorkspacePlayers, window, cx| {
                if !window.has_active_dialog(cx) {
                    this.select_workspace(WorkspaceId::Players, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SelectWorkspaceExtras, window, cx| {
                if !window.has_active_dialog(cx) {
                    this.select_workspace(WorkspaceId::Extras, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.open_settings_modal(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenCommandPalette, window, cx| {
                this.open_command_palette(window, cx);
            }))
            // macOS enables a menu item when its action has a handler, so these
            // handlers exist only where the action does something.
            .when(active.is_some_and(WorkspaceId::has_search), |el| {
                el.on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                    if !window.has_active_dialog(cx) {
                        this.focus_active_search(window, cx);
                    }
                }))
            })
            .on_action(cx.listener(|this, _: &OpenAbout, window, cx| {
                if !window.has_active_dialog(cx) {
                    this.open_about_modal(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenDiagnostics, window, cx| {
                if !window.has_active_dialog(cx) {
                    this.open_diagnostics_modal(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenDatabaseBackup, window, cx| {
                if !window.has_active_dialog(cx) {
                    this.handle_workspace_event(
                        WorkspaceEvent::OpenExtrasTool {
                            tool: "backup".into(),
                        },
                        window,
                        cx,
                    );
                }
            }))
            .on_action(cx.listener(|this, _: &OpenLibraryFile, window, cx| {
                this.open_library_file_dialog(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ManageProfiles, window, cx| {
                this.open_settings_modal_at(SettingsCategory::Profiles, window, cx);
            }))
            .when(self.profile.modified, |el| {
                el.on_action(cx.listener(|this, _: &ShowProfileChanges, window, cx| {
                    this.open_settings_modal_at(SettingsCategory::Profiles, window, cx);
                }))
            })
            .on_action(cx.listener(|this, _: &ImportMatchFiles, window, cx| {
                if !window.has_active_dialog(cx) {
                    this.prompt_import_paths(false, window, cx);
                }
            }))
            .when(self.current_export_match(cx).is_some(), |el| {
                el.on_action(cx.listener(|this, _: &ExportCurrentMatch, window, cx| {
                    this.export_current_match(window, cx)
                }))
            })
            .on_action(cx.listener(|this, _: &ImportMatchFolder, window, cx| {
                if !window.has_active_dialog(cx) {
                    this.prompt_import_paths(true, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NewPlayMatch, window, cx| {
                if !window.has_active_dialog(cx) {
                    this.select_workspace(WorkspaceId::Play, window, cx);
                    if let Some(play) = this.workspaces.play.clone() {
                        play.update(cx, |ws, cx| ws.open_new_match_setup(window, cx));
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &SetPaletteGraphite, window, cx| {
                if this.awaiting_startup_profile {
                    return;
                }
                let mode = cx
                    .try_global::<NeonTheme>()
                    .map(|t| t.mode)
                    .unwrap_or_default();
                this.apply_appearance(NeonPaletteId::Graphite, mode, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SetPaletteClub, window, cx| {
                if this.awaiting_startup_profile {
                    return;
                }
                let mode = cx
                    .try_global::<NeonTheme>()
                    .map(|t| t.mode)
                    .unwrap_or_default();
                this.apply_appearance(NeonPaletteId::Club, mode, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SetPalettePaper, window, cx| {
                if this.awaiting_startup_profile {
                    return;
                }
                let mode = cx
                    .try_global::<NeonTheme>()
                    .map(|t| t.mode)
                    .unwrap_or_default();
                this.apply_appearance(NeonPaletteId::Paper, mode, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SetPaletteOcean, window, cx| {
                if this.awaiting_startup_profile {
                    return;
                }
                let mode = cx
                    .try_global::<NeonTheme>()
                    .map(|t| t.mode)
                    .unwrap_or_default();
                this.apply_appearance(NeonPaletteId::Ocean, mode, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SetPaletteLeonie, window, cx| {
                if this.awaiting_startup_profile {
                    return;
                }
                let mode = cx
                    .try_global::<NeonTheme>()
                    .map(|t| t.mode)
                    .unwrap_or_default();
                this.apply_appearance(NeonPaletteId::Leonie, mode, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SetModeLight, window, cx| {
                if this.awaiting_startup_profile {
                    return;
                }
                let palette = cx
                    .try_global::<NeonTheme>()
                    .map(|t| t.palette_id)
                    .unwrap_or_default();
                this.apply_appearance(palette, ThemeMode::Light, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SetModeDark, window, cx| {
                if this.awaiting_startup_profile {
                    return;
                }
                let palette = cx
                    .try_global::<NeonTheme>()
                    .map(|t| t.palette_id)
                    .unwrap_or_default();
                this.apply_appearance(palette, ThemeMode::Dark, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SetModeSystem, window, cx| {
                if this.awaiting_startup_profile {
                    return;
                }
                let palette = cx
                    .try_global::<NeonTheme>()
                    .map(|t| t.palette_id)
                    .unwrap_or_default();
                this.apply_appearance(palette, ThemeMode::System, window, cx);
            }))
            .on_action(|_: &OpenUserGuide, _, cx| {
                cx.open_url(USER_GUIDE_URL);
            })
            .on_action(|_: &OpenNeonGammonManual, _, cx| {
                cx.open_url(NEONGAMMON_MANUAL_URL);
            })
            // Analysis menu items act only while Analysis shows a match.
            .when(analysis_active, |el| {
                el.on_action(cx.listener(|this, action: &AnalyzeGame, window, cx| {
                    this.forward_analysis_action(window, cx, |ws, window, cx| {
                        ws.on_analyze_game(action, window, cx);
                    });
                }))
                .on_action(cx.listener(|this, action: &AnalyzeMatch, window, cx| {
                    this.forward_analysis_action(window, cx, |ws, window, cx| {
                        ws.on_analyze_match(action, window, cx);
                    });
                }))
                .on_action(cx.listener(|this, action: &PrevPosition, window, cx| {
                    this.forward_analysis_action(window, cx, |ws, window, cx| {
                        ws.on_prev_position(action, window, cx);
                    });
                }))
                .on_action(cx.listener(|this, action: &NextPosition, window, cx| {
                    this.forward_analysis_action(window, cx, |ws, window, cx| {
                        ws.on_next_position(action, window, cx);
                    });
                }))
                .on_action(cx.listener(|this, action: &PrevError, window, cx| {
                    this.forward_analysis_action(window, cx, |ws, window, cx| {
                        ws.on_prev_error(action, window, cx);
                    });
                }))
                .on_action(cx.listener(|this, action: &NextError, window, cx| {
                    this.forward_analysis_action(window, cx, |ws, window, cx| {
                        ws.on_next_error(action, window, cx);
                    });
                }))
                .on_action(cx.listener(|this, action: &ToggleDiceEquity, window, cx| {
                    this.forward_analysis_action(window, cx, |ws, window, cx| {
                        ws.on_toggle_dice_equity(action, window, cx);
                    });
                }))
                .on_action(cx.listener(|this, action: &RolloutChecker, window, cx| {
                    this.forward_analysis_action(window, cx, |ws, window, cx| {
                        ws.on_rollout_checker(action, window, cx);
                    });
                }))
                .when(self.can_rollout_cube(cx), |el| {
                    el.on_action(cx.listener(|this, action: &RolloutCube, window, cx| {
                        this.forward_analysis_action(window, cx, |ws, window, cx| {
                            ws.on_rollout_cube(action, window, cx);
                        });
                    }))
                })
                .on_action(cx.listener(
                    |this, action: &CopyPositionId, window, cx| {
                        this.forward_analysis_action(window, cx, |ws, window, cx| {
                            ws.on_copy_position_id(action, window, cx);
                        });
                    },
                ))
            })
            .when(players_active, |el| {
                el.on_action(cx.listener(|this, _: &PlayersTabProfile, window, cx| {
                    this.forward_players_action(window, cx, |ws, _, cx| {
                        ws.set_detail_tab(PlayersTab::Profile.into(), cx);
                    });
                }))
                .on_action(cx.listener(|this, _: &PlayersTabStats, window, cx| {
                    this.forward_players_action(window, cx, |ws, _, cx| {
                        ws.set_detail_tab(PlayersTab::Stats.into(), cx);
                    });
                }))
                .on_action(cx.listener(|this, _: &PlayersTabInsights, window, cx| {
                    this.forward_players_action(window, cx, |ws, _, cx| {
                        ws.set_detail_tab(PlayersTab::Insights.into(), cx);
                    });
                }))
                .on_action(cx.listener(|this, _: &PlayersNavigateBack, window, cx| {
                    this.forward_players_action(window, cx, |ws, window, cx| {
                        ws.navigate_back(window, cx);
                    });
                }))
                .on_action(cx.listener(|this, _: &PlayersNavigateForward, window, cx| {
                    this.forward_players_action(window, cx, |ws, window, cx| {
                        ws.navigate_forward(window, cx);
                    });
                }))
                .on_action(cx.listener(
                    |this, _: &PlayersRefresh, window, cx| {
                        this.forward_players_action(window, cx, |ws, _, cx| {
                            ws.mark_dirty_or_refresh(cx);
                        });
                    },
                ))
            })
            .when(positions_active, |el| {
                el.on_action(cx.listener(|this, _: &PositionsTabSaved, window, cx| {
                    this.forward_positions_action(window, cx, |ws, _, cx| {
                        ws.select_sub_view(PositionsSubView::SavedPositions, cx);
                    });
                }))
                .on_action(cx.listener(|this, _: &PositionsTabDecisions, window, cx| {
                    this.forward_positions_action(window, cx, |ws, _, cx| {
                        ws.select_sub_view(PositionsSubView::DecisionSearch, cx);
                    });
                }))
                .on_action(cx.listener(|this, _: &PositionsTabSimilar, window, cx| {
                    this.forward_positions_action(window, cx, |ws, _, cx| {
                        ws.select_sub_view(PositionsSubView::SimilarPositions, cx);
                    });
                }))
                .on_action(cx.listener(|this, _: &PositionsRefresh, window, cx| {
                    this.forward_positions_action(window, cx, |ws, _, cx| {
                        ws.mark_dirty_or_refresh(cx);
                    });
                }))
                .on_action(cx.listener(|this, _: &PositionsNewPosition, window, cx| {
                    this.forward_positions_action(window, cx, |ws, window, cx| {
                        ws.open_new_position_editor(window, cx);
                    });
                }))
                .on_action(cx.listener(
                    |this, _: &crate::keybindings::PositionsPractice, window, cx| {
                        this.forward_positions_action(window, cx, |ws, window, cx| {
                            ws.review_shortcut("p", window, cx)
                        });
                    },
                ))
                .on_action(cx.listener(
                    |this, _: &crate::keybindings::PositionsSimilar, window, cx| {
                        this.forward_positions_action(window, cx, |ws, window, cx| {
                            ws.review_shortcut("s", window, cx)
                        });
                    },
                ))
                .on_action(
                    cx.listener(|this, _: &crate::keybindings::PositionsPin, window, cx| {
                        this.forward_positions_action(window, cx, |ws, window, cx| {
                            ws.review_shortcut("c", window, cx)
                        });
                    }),
                )
                .on_action(cx.listener(
                    |this, _: &crate::keybindings::PositionsReturn, window, cx| {
                        this.forward_positions_action(window, cx, |ws, window, cx| {
                            ws.review_shortcut("cmd-[", window, cx)
                        });
                    },
                ))
                .on_action(cx.listener(
                    |this, _: &PositionsToggleBookmark, window, cx| {
                        this.forward_positions_action(window, cx, |ws, _, cx| {
                            ws.toggle_selected_bookmark(cx);
                        });
                    },
                ))
            })
            .when(library_active, |el| {
                el.on_action(cx.listener(|this, _: &LibraryRefresh, window, cx| {
                    this.forward_library_action(window, cx, |ws, _, cx| {
                        ws.refresh_from_shortcut(cx);
                    });
                }))
                .on_action(cx.listener(|this, _: &LibrarySelectPage, window, cx| {
                    this.forward_library_action(window, cx, |ws, _, cx| {
                        ws.select_current_page(cx);
                    });
                }))
                .on_action(cx.listener(|this, _: &LibraryToggleInspector, window, cx| {
                    this.forward_library_action(window, cx, |ws, _, cx| {
                        ws.toggle_inspector(cx);
                    });
                }))
                .on_action(cx.listener(|this, _: &LibraryRowNext, window, cx| {
                    this.forward_library_action(window, cx, |ws, _, cx| {
                        ws.move_focus_row(1, cx);
                    });
                }))
                .on_action(cx.listener(|this, _: &LibraryRowPrev, window, cx| {
                    this.forward_library_action(window, cx, |ws, _, cx| {
                        ws.move_focus_row(-1, cx);
                    });
                }))
                .on_action(
                    cx.listener(|this, _: &LibraryToggleRowSelection, window, cx| {
                        this.forward_library_action(window, cx, |ws, _, cx| {
                            ws.toggle_focused_row_selection(cx);
                        });
                    }),
                )
                .on_action(
                    cx.listener(|this, _: &LibraryOpenFocusedMatch, window, cx| {
                        this.forward_library_action(window, cx, |ws, _, cx| {
                            ws.open_focused_row(cx);
                        });
                    }),
                )
                .on_action(cx.listener(
                    |this, _: &LibraryDismiss, window, cx| {
                        this.forward_library_action(window, cx, |ws, _, cx| {
                            ws.handle_escape(cx);
                        });
                    },
                ))
            })
            .when(active.is_some_and(WorkspaceId::has_resizable_panes), |el| {
                el.on_action(cx.listener(|this, action: &ResetPaneWidths, window, cx| {
                    if this.view == AppView::Workspace(WorkspaceId::Study)
                        && !window.has_active_dialog(cx)
                        && let Some(study) = this.workspaces.study.clone()
                    {
                        study.update(cx, |ws, cx| ws.reset_pane_widths(cx));
                        return;
                    }
                    if this.view == AppView::Workspace(WorkspaceId::Positions)
                        && !window.has_active_dialog(cx)
                        && let Some(positions) = this.workspaces.positions.clone()
                    {
                        positions.update(cx, |ws, cx| ws.reset_preview_width(cx));
                        return;
                    }
                    if this.view == AppView::Workspace(WorkspaceId::Library)
                        && !window.has_active_dialog(cx)
                        && let Some(library) = this.workspaces.library.clone()
                    {
                        library.update(cx, |ws, cx| ws.reset_pane_widths(cx));
                        return;
                    }
                    this.forward_analysis_action(window, cx, |ws, window, cx| {
                        ws.on_reset_pane_widths(action, window, cx);
                    });
                }))
            })
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" && this.open_popover.is_some() {
                    this.set_open_popover(None, cx);
                    cx.notify();
                }
            }))
            .relative()
            .child(
                self.header_view.clone().cached(
                    StyleRefinement::default()
                        .w_full()
                        .h(px(48.0))
                        .flex_shrink_0(),
                ),
            )
            .when_some(bootstrap_problem, |this, problem| {
                this.child(
                    div().px(px(16.0)).pt(px(10.0)).child(
                        StatusBanner::new("bootstrap-error-banner", BannerKind::Error, problem)
                            .palette(p),
                    ),
                )
            })
            .when_some(db_failure, |this, failure| {
                let retry_shell = shell_for_db_retry.clone();
                this.child(
                    div().px(px(16.0)).pt(px(10.0)).child(
                        StatusBanner::new(
                            "backend-connection-error-banner",
                            BannerKind::Error,
                            failure.text,
                        )
                        .title(failure.title)
                        .palette(p)
                        .on_retry(
                            I18n::t(locale, "workspace", "retry"),
                            move |_, window, cx| {
                                retry_shell.update(cx, |s, cx| {
                                    s.boot_backend_async(window, cx);
                                });
                            },
                        ),
                    ),
                )
            })
            .when(self.benchmark_busy, |this| {
                this.child(
                    div().px(px(16.0)).pt(px(10.0)).child(
                        StatusBanner::new(
                            "global-benchmark-busy-banner",
                            BannerKind::Warning,
                            I18n::t(locale, "workspace", "globalBusy"),
                        )
                        .palette(p),
                    ),
                )
            })
            .when_some(notices_strip, |this, strip| this.child(strip))
            .child(div().v_flex().flex_1().min_h(px(0.0)).child(content))
            .child(
                self.footer_view.clone().cached(
                    StyleRefinement::default()
                        .w_full()
                        .h(px(32.0))
                        .flex_shrink_0(),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neondojo::configuration::{ConfigurationLocale, UpdateConfiguration};
    use neondojo::runtime::CoreConfig;

    #[gpui_kit::test]
    async fn reopened_window_checks_engines_on_the_connected_runtime(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let handle = cx.update(|cx| {
            cx.background_executor().allow_parking();
            gpui_kit::init(cx);
            TokioBridge::init(cx).unwrap();
            crate::configure_app(LocalUiState::default(), false, cx);
            TokioBridge::handle(cx)
        });
        let path = dir.path().join("library.sqlite3");
        let (runtime, facade) = handle
            .block_on(boot_core_runtime(None, CoreConfig::on_library(path)))
            .unwrap();
        let (shell, initial) = cx.update(|cx| {
            cx.update_global::<DesktopAppContext, _>(|ctx, _| ctx.set_connected(runtime, facade));
            let (_, shell) = gpui_kit::open_window(Default::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .unwrap();
            let initial = shell.read(cx).engine_status.clone();
            (shell, initial)
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let checked = loop {
            cx.run_until_parked();
            let status = cx.read(|cx| shell.read(cx).engine_status.clone());
            if status != initial || std::time::Instant::now() >= deadline {
                break status;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let runtime = cx.update(|cx| {
            cx.update_global::<DesktopAppContext, _>(|ctx, _| ctx.take_runtime_for_shutdown())
        });
        handle.block_on(shutdown_core_runtime(runtime.unwrap()));
        assert_eq!(initial, FooterEngineStatus::all(EngineHealth::Busy));
        for health in [
            checked.gnubg_health,
            checked.neongammon_health,
            checked.puretd_health,
            checked.tachiai_health,
        ] {
            assert!(matches!(
                health,
                EngineHealth::Ready | EngineHealth::Unavailable
            ));
        }
    }

    #[gpui_kit::test]
    fn footer_only_shows_ready_engines(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt;

        let (window, shell) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(Default::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .unwrap()
        });

        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |shell, cx| {
                shell.set_engine_status(
                    FooterEngineStatus {
                        gnubg_health: EngineHealth::Unavailable,
                        neongammon_health: EngineHealth::Ready,
                        puretd_health: EngineHealth::Busy,
                        tachiai_health: EngineHealth::Warning,
                    },
                    cx,
                );
            });
            window.render_frame(cx);
            assert!(window.find("footer-neongammon-trigger").visible());
            assert!(window.try_find("footer-gnubg-trigger").is_none());
            assert!(window.try_find("footer-puretd-trigger").is_none());
            assert!(window.try_find("footer-tachiai-trigger").is_none());

            shell.update(cx, |shell, cx| shell.set_gnubg_availability(true, cx));
            window.render_frame(cx);
            assert!(window.find("footer-gnubg-trigger").visible());

            shell.update(cx, |shell, cx| shell.set_gnubg_availability(false, cx));
            window.render_frame(cx);
            assert!(window.try_find("footer-gnubg-trigger").is_none());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn footer_fits_all_engine_indicators_at_minimum_width(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{Bounds, WindowBounds, WindowOptions, size, test::TestWindowExt};

        let (window, shell) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            crate::i18n::set_locale(Locale::De, cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(1200.), px(720.)),
                ))),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .unwrap()
        });

        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |shell, cx| {
                shell.active_jobs = 3;
                shell.set_engine_status(FooterEngineStatus::all(EngineHealth::Ready), cx);
            });
            window.render_frame(cx);
            let footer = window.find("app-footer").bounds();
            let appearance = window.find("footer-appearance-trigger").bounds();
            for id in [
                "footer-gnubg-trigger",
                "footer-neongammon-trigger",
                "footer-puretd-trigger",
                "footer-tachiai-trigger",
                "footer-active-jobs",
            ] {
                let item = window.find(id);
                assert!(item.visible(), "{id} should be visible");
                assert!(
                    item.bounds().left() >= footer.left(),
                    "{id} overlaps the left edge"
                );
                assert!(
                    item.bounds().right() <= appearance.left(),
                    "{id} overlaps Appearance"
                );
            }
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn help_opens_the_published_manuals(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{WindowOptions, test::TestWindowExt};

        let (window, _) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .unwrap()
        });
        for (button, url) in [
            (
                "help-user-guide",
                "https://hendrikreh.github.io/neondojo/user-guide/",
            ),
            (
                "help-neongammon-manual",
                "https://hendrikreh.github.io/neongammon/",
            ),
        ] {
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.click("header-help-button", cx);
                window.render_frame(cx);
                window.click(button, cx);
            })
            .unwrap();

            assert_eq!(cx.opened_url().as_deref(), Some(url), "{button}");
        }
    }

    #[gpui_kit::test]
    fn quit_and_close_confirm_before_exiting(cx: &mut gpui_kit::TestAppContext) {
        use crate::keybindings::{CloseWindow, Quit};
        use gpui_kit::{
            WindowOptions,
            test::{TestQueryExt, TestWindowExt},
        };

        let (window, shell) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .unwrap()
        });
        let may_quit = |cx: &mut gpui_kit::TestAppContext| cx.update(exit_guard::may_quit);

        // ⌘Q opens the NeonDojo Quit modal; Cancel keeps the window open.
        cx.dispatch_action(window, Quit);
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(window.find_by_label("Quit NeonDojo?").visible());
            assert_eq!(
                window.find("exit-confirm-message").label(),
                Some("Are you sure you want to quit NeonDojo?")
            );
            assert!(window.try_find("exit-confirm-active-jobs").is_none());
        })
        .unwrap();
        assert!(!may_quit(cx), "a second request waits for the open modal");
        cx.update_window(window, |_, window, cx| {
            window.click("exit-confirm-cancel", cx);
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.windows().len()), 1);

        // Active analyses are called out in a warning banner; Escape cancels.
        cx.update(|cx| {
            shell.update(cx, |s, _| s.active_jobs = 2);
        });
        cx.dispatch_action(window, Quit);
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find_by_label("Quit NeonDojo?").visible());
            let banner = window.find("exit-confirm-active-jobs");
            assert!(banner.visible());
            assert!(
                banner
                    .label()
                    .is_some_and(|l| l.starts_with("2 analyses are still running.")),
                "{:?}",
                banner.label()
            );
            window.press("escape", cx);
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.windows().len()), 1);

        // ⌘W asks with the close wording; Cancel keeps the window open,
        // Close Window closes it.
        cx.dispatch_action(window, CloseWindow);
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find_by_label("Close NeonDojo window?").visible());
            assert_eq!(
                window.find("exit-confirm-message").label(),
                Some("Are you sure you want to close this window?")
            );
            assert_eq!(
                window.find("exit-confirm-accept").label(),
                Some("Close Window")
            );
            window.click("exit-confirm-cancel", cx);
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.windows().len()), 1);

        cx.dispatch_action(window, CloseWindow);
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("exit-confirm-accept", cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.windows().is_empty()), "window closed");

        // Confirming Quit proceeds via Return and marks exit_confirmed.
        let (window, shell) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .unwrap()
        });
        cx.dispatch_action(window, Quit);
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find_by_label("Quit NeonDojo?").visible());
            assert_eq!(
                window.find("exit-confirm-accept").label(),
                Some("Quit NeonDojo")
            );
            window.press("enter", cx);
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
        })
        .unwrap();
        cx.run_until_parked();
        assert!(cx.read(|cx| shell.read(cx).exit_confirmed));
    }

    #[gpui_kit::test]
    fn exit_confirmation_waits_for_an_in_app_restore(cx: &mut gpui_kit::TestAppContext) {
        use crate::keybindings::{CloseWindow, Quit};
        use gpui_kit::{WindowOptions, test::TestWindowExt};

        let (window, _) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .unwrap()
        });
        let busy = cx
            .update_window(window, |_, window, cx| {
                let busy = ModalBusyLock::new_entity(true, cx);
                open_modal_dialog(
                    window,
                    cx,
                    ModalConfig::new(crate::i18n::UiText::Literal("Restore Backup".into()))
                        .busy_lock(busy.clone()),
                    |_, _| div().into_any_element(),
                    None::<fn(&mut Window, &mut App) -> AnyElement>,
                    None,
                );
                busy
            })
            .unwrap();

        cx.dispatch_action(window, Quit);
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(
                window.try_find("exit-confirm-accept").is_none(),
                "quit must leave the busy restore dialog on top"
            );
        })
        .unwrap();

        cx.dispatch_action(window, CloseWindow);
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(
                window.try_find("exit-confirm-accept").is_none(),
                "close must leave the busy restore dialog on top"
            );
            busy.set_busy_cx(false, cx);
            window.close_dialog(cx);
            assert!(!window.has_active_dialog(cx));
        })
        .unwrap();

        cx.dispatch_action(window, CloseWindow);
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("exit-confirm-accept").visible());
        })
        .unwrap();
    }

    /// Without a backend, saving fails, so the follow-up modal is covered too.
    #[gpui_kit::test]
    fn quit_and_close_ask_before_dropping_unsaved_notes(cx: &mut gpui_kit::TestAppContext) {
        use crate::keybindings::{CloseWindow, Quit};
        use crate::workspaces::analysis::state::NoteTargetKey;
        use gpui_kit::{
            WindowOptions,
            test::{TestQueryExt, TestWindowExt},
        };
        use neondojo::annotations::AnnotationKind;

        let (window, shell) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .unwrap()
        });
        let analysis = cx
            .update_window(window, |_, window, cx| {
                shell.update(cx, |s, cx| {
                    s.select_workspace(WorkspaceId::Analysis, window, cx)
                });
                shell.read(cx).analysis_workspace().unwrap()
            })
            .unwrap();
        let may_quit = |cx: &mut gpui_kit::TestAppContext| cx.update(exit_guard::may_quit);

        cx.update(|cx| {
            let drafts = analysis.read(cx).notes_drafts.clone();
            drafts.update(cx, |drafts, _| {
                drafts
                    .ensure_entry(NoteTargetKey {
                        kind: AnnotationKind::Position,
                        target_id: uuid::Uuid::new_v4(),
                    })
                    .set_comment("Prime before hitting".into())
                    .unwrap();
            });
        });

        // ⌘Q asks; Cancel keeps the app and the draft.
        cx.dispatch_action(window, Quit);
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .find_by_label("Save your notes before quitting?")
                    .visible()
            );
            let banner = window.find("exit-unsaved-notes-banner");
            assert!(banner.visible());
            assert!(
                banner
                    .label()
                    .is_some_and(|l| l.starts_with("1 note has unsaved changes")),
                "{:?}",
                banner.label()
            );
        })
        .unwrap();
        assert!(!may_quit(cx), "a second request waits for the open modal");
        cx.update_window(window, |_, window, cx| {
            window.click("exit-unsaved-notes-cancel", cx);
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.read(|cx| analysis.read(cx).unsaved_note_count(cx)), 1);

        // Save fails without a backend; Keep Editing returns to Analysis.
        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |s, cx| {
                s.select_workspace(WorkspaceId::Play, window, cx)
            });
        })
        .unwrap();
        cx.dispatch_action(window, Quit);
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("exit-unsaved-notes-save", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .find_by_label("Not all notes could be saved")
                    .visible()
            );
            window.click("exit-save-failed-keep-editing", cx);
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(
            cx.read(|cx| shell.read(cx).view),
            AppView::Workspace(WorkspaceId::Analysis)
        );
        assert_eq!(cx.read(|cx| analysis.read(cx).unsaved_note_count(cx)), 1);

        // ⌘W asks with the close wording; Don't Save closes the window.
        cx.dispatch_action(window, CloseWindow);
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .find_by_label("Save your notes before closing the window?")
                    .visible()
            );
            window.click("exit-unsaved-notes-discard", cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.windows().is_empty()), "window closed");
    }

    #[gpui_kit::test]
    async fn german_exit_dialogs_keep_buttons_within_dialog_bounds(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{Bounds, WindowBounds, WindowOptions, point, size, test::TestWindowExt};

        let (window, _) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(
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
            .unwrap()
        });

        let assert_buttons_fit = |window: &mut Window,
                                  cx: &mut gpui_kit::App,
                                  body_id: &'static str,
                                  button_ids: &[&'static str]| {
            window.render_frame(cx);
            let body = window.find(body_id);
            assert!(body.visible(), "{body_id} must be visible in German");
            let max_right = body.bounds().right() + px(2.0);
            for &btn_id in button_ids {
                let btn = window.find(btn_id);
                assert!(btn.visible(), "DE {btn_id} must be visible");
                assert!(
                    btn.bounds().right() <= max_right,
                    "DE {btn_id} ({:?}) overflows {body_id} right ({:?})",
                    btn.bounds(),
                    max_right
                );
            }
            window.press("escape", cx);
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
        };

        let (quit_fut, close_fut, notes_fut, failed_fut, recovered_fut) = cx
            .update_window(window, |_, window, cx| {
                let quit_fut = exit_guard::prompt_confirm(ExitIntent::Quit, 2, window, cx);
                assert_buttons_fit(
                    window,
                    cx,
                    "exit-confirm-dialog-body",
                    &["exit-confirm-cancel", "exit-confirm-accept"],
                );

                let close_fut = exit_guard::prompt_confirm(ExitIntent::CloseWindow, 0, window, cx);
                assert_buttons_fit(
                    window,
                    cx,
                    "exit-confirm-dialog-body",
                    &["exit-confirm-cancel", "exit-confirm-accept"],
                );

                let notes_fut =
                    exit_guard::prompt_unsaved_notes("exitQuitTitle", "exitDetail", 3, window, cx);
                assert_buttons_fit(
                    window,
                    cx,
                    "exit-unsaved-notes-body",
                    &[
                        "exit-unsaved-notes-cancel",
                        "exit-unsaved-notes-discard",
                        "exit-unsaved-notes-save",
                    ],
                );

                let failed_fut =
                    exit_guard::prompt_unsaved_notes_save_failed("exitDiscardQuit", 2, window, cx);
                assert_buttons_fit(
                    window,
                    cx,
                    "exit-save-failed-body",
                    &["exit-save-failed-discard", "exit-save-failed-keep-editing"],
                );

                let recovered_fut = exit_guard::prompt_recovered_notes(window, cx);
                assert_buttons_fit(
                    window,
                    cx,
                    "exit-recovered-notes-body",
                    &[
                        "exit-recovered-notes-cancel",
                        "exit-recovered-notes-discard",
                        "exit-recovered-notes-copy",
                    ],
                );

                (quit_fut, close_fut, notes_fut, failed_fut, recovered_fut)
            })
            .unwrap();

        assert!(!quit_fut.await);
        assert!(!close_fut.await);
        assert_eq!(notes_fut.await, UnsavedNotesChoice::Cancel);
        assert!(!failed_fut.await);
        assert_eq!(recovered_fut.await, RecoveredNotesChoice::Cancel);
    }

    #[gpui_kit::test]
    fn cancelling_library_switch_keeps_unsaved_notes(cx: &mut gpui_kit::TestAppContext) {
        use crate::workspaces::analysis::state::NoteTargetKey;
        use gpui_kit::{
            WindowOptions,
            test::{TestQueryExt, TestWindowExt},
        };
        use neondojo::annotations::AnnotationKind;

        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.sqlite3");
        let replacement = dir.path().join("replacement.sqlite3");
        let (window, shell) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            // The library file sheet inspects its rows on Tokio threads.
            cx.background_executor().allow_parking();
            TokioBridge::init(cx).unwrap();
            cx.update_global::<DesktopAppContext, _>(|ctx, _| {
                ctx.bootstrap.library = Some(original.clone());
                ctx.bootstrap.bootstrap_file = dir.path().join("bootstrap.json");
            });
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |shell, cx| {
                shell.select_workspace(WorkspaceId::Analysis, window, cx);
                let analysis = shell.analysis_workspace().unwrap();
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
                            .set_comment("Prime before hitting".into())
                            .unwrap();
                    });
                shell.open_library_file_dialog(window, cx);
            });
            window.render_frame(cx);
            window.click("library-file-new", cx);
        })
        .unwrap();
        cx.simulate_new_path_selection(|_| Some(replacement.clone()));
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .find_by_label("Save your notes before switching libraries?")
                    .visible()
            );
            window.click("exit-unsaved-notes-cancel", cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.read(|cx| shell.read(cx).unsaved_note_count(cx)), 1);
        assert_eq!(
            cx.read(|cx| cx.global::<DesktopAppContext>().bootstrap.library.clone()),
            Some(original)
        );
        assert!(!replacement.exists());
    }

    #[gpui_kit::test]
    fn retention_hidden_analysis_ticks_reuse_shell_in_play(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{WindowOptions, test::TestWindowExt};
        let (window, shell) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .unwrap()
        });
        let (analysis, jobs) = cx
            .update_window(window, |_, window, cx| {
                shell.update(cx, |s, cx| {
                    s.select_workspace(WorkspaceId::Analysis, window, cx)
                });
                let analysis = shell.read(cx).analysis_workspace().unwrap();
                let jobs = analysis.read(cx).job_controller.clone();
                shell.update(cx, |s, cx| {
                    s.select_workspace(WorkspaceId::Play, window, cx)
                });
                (analysis, jobs)
            })
            .unwrap();
        cx.run_until_parked();
        let before = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.reset_layout_stats();
                shell.read(cx).render_count
            })
            .unwrap();
        for _ in 0..3 {
            cx.update(|cx| {
                jobs.update(cx, |_, cx| cx.notify());
                analysis.update(cx, |_, cx| cx.notify());
            });
            cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
                .unwrap();
        }
        cx.update_window(window, |_, window, cx| {
            assert!(window.layout_stats().views_reused > 0);
            assert_eq!(
                shell.read(cx).render_count,
                before,
                "hidden Analysis invalidated AppShell"
            );
        })
        .unwrap();
    }

    #[tokio::test]
    async fn a_missing_library_or_volume_has_localized_recovery_guidance() {
        use neondojo::runtime::{CoreConfig, CoreRuntime};

        let folder = tempfile::tempdir().unwrap();
        for path in [
            folder.path().join("missing.sqlite3"),
            folder.path().join("unmounted").join("library.sqlite3"),
        ] {
            let error = CoreRuntime::start(CoreConfig::on_existing_library(path.clone()))
                .await
                .err()
                .expect("missing library must not be created");
            let mut context = DesktopAppContext::new(crate::app_context::ResolvedBootstrap {
                library: Some(path.clone()),
                ..crate::app_context::resolve_bootstrap_from_path(
                    &folder.path().join("bootstrap.json"),
                    &[],
                )
            });
            context.set_failed_error(&error);
            let banner = db_failure(&context, Locale::De).unwrap();
            assert!(
                banner.text.contains("Schließe das Laufwerk an"),
                "{}",
                banner.text
            );
            assert!(
                banner.text.contains("Ablage → Bibliotheksdatei…"),
                "{}",
                banner.text
            );
            assert!(
                banner
                    .text
                    .contains(path.file_name().unwrap().to_str().unwrap())
            );
            assert!(!path.exists());
        }

        let error = anyhow::Error::from(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
            .context("Inspect the library volume");
        let mut context = DesktopAppContext::new(crate::app_context::resolve_bootstrap_from_path(
            &folder.path().join("bootstrap.json"),
            &[],
        ));
        context.set_failed_error(&error);
        let banner = db_failure(&context, Locale::En).unwrap();
        assert!(
            banner
                .text
                .contains("Inspect the library volume: permission denied"),
            "{}",
            banner.text
        );
    }

    /// A start that fails because the library is open elsewhere names the
    /// library file and says why in the user's language; retrying opens it
    /// again.
    #[tokio::test]
    async fn a_library_open_elsewhere_is_explained_in_each_language() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("library.sqlite3");
        let owner = neondojo::library::Library::open(path.clone())
            .await
            .unwrap();
        let refused = neondojo::runtime::CoreRuntime::start(
            neondojo::runtime::CoreConfig::on_library(path.clone()),
        )
        .await
        .err()
        .expect("the library is already open");

        let mut ctx = DesktopAppContext::new(crate::app_context::ResolvedBootstrap {
            library: Some(path.clone()),
            ..crate::app_context::resolve_bootstrap_from_path(
                &folder.path().join("bootstrap.json"),
                &[],
            )
        });
        ctx.set_failed_error(&refused);
        let shown = path.canonicalize().unwrap().display().to_string();
        let english = db_failure(&ctx, Locale::En).unwrap();
        assert_eq!(english.title, "The library could not be opened.");
        assert_eq!(
            english.text,
            format!(
                "Library ({}): The library {shown} is already open in another NeonDojo window or \
                 process.",
                path.display()
            )
        );
        let german = db_failure(&ctx, Locale::De).unwrap();
        assert_eq!(german.title, "Die Bibliothek konnte nicht geöffnet werden.");
        assert_eq!(
            german.text,
            format!(
                "Bibliothek ({}): Die Bibliothek {shown} ist bereits in einem anderen \
                 NeonDojo-Fenster oder -Prozess geöffnet.",
                path.display()
            )
        );

        // Another failure on a library keeps its own message.
        ctx.set_failed("disk full");
        assert_eq!(
            db_failure(&ctx, Locale::En).unwrap().text,
            format!("Library ({}): disk full", path.display())
        );

        owner.close().await.unwrap();
    }

    #[tokio::test]
    async fn first_run_persists_language_changes_across_restarts_on_a_library() {
        let folder = tempfile::tempdir().unwrap();
        let bootstrap = crate::app_context::ResolvedBootstrap {
            library: Some(folder.path().join("library.sqlite3")),
            ..crate::app_context::resolve_bootstrap_from_path(
                &folder.path().join("bootstrap.json"),
                &[],
            )
        };
        assert_eq!(
            bootstrap.library_display_path(),
            folder.path().join("library.sqlite3").display().to_string()
        );
        neondojo::library::Library::open(bootstrap.library.clone().unwrap())
            .await
            .unwrap()
            .close()
            .await
            .unwrap();
        language_survives_restarts(|| bootstrap.to_core_config().unwrap()).await;
    }

    /// Start the core twice the way the app does: the first start creates the
    /// configuration, the second finds the language chosen in the first.
    async fn language_survives_restarts(core: impl Fn() -> CoreConfig) {
        let mut profile_id = None;
        for (expected, selected) in [
            (ConfigurationLocale::En, ConfigurationLocale::De),
            (ConfigurationLocale::De, ConfigurationLocale::En),
        ] {
            let core = core();
            let (runtime, facade, state) = boot_core_and_snapshot(None, core).await.unwrap();
            assert_eq!(state.current_configuration.general.locale, expected);
            assert_eq!(state.active_profile.name, "Standard");
            assert_eq!(
                *profile_id.get_or_insert(state.active_profile.id),
                state.active_profile.id
            );

            let mut configuration = state.current_configuration;
            configuration.general.locale = selected.clone();
            facade
                .save_configuration(UpdateConfiguration {
                    expected_revision: state.revision,
                    configuration,
                })
                .await
                .unwrap();
            let saved = facade.get_configuration().await.unwrap();
            assert_eq!(saved.current_configuration.general.locale, selected);
            assert_eq!(facade.list_profiles().await.unwrap().len(), 1);
            Arc::into_inner(runtime).unwrap().shutdown().await.unwrap();
        }
    }

    #[gpui_kit::test]
    async fn header_popovers_anchor_to_triggers_in_german_locale(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{WindowOptions, base::Root, test::TestWindowExt};

        let (window, shell) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            crate::i18n::set_locale(Locale::De, cx);
            let mut shell_slot = None;
            let (window, _) = gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let s = cx.new(|cx| AppShell::new(None, window, cx));
                shell_slot = Some(s.clone());
                cx.new(|cx| Root::new(s, window, cx))
            })
            .expect("open shell window");
            (window, shell_slot.unwrap())
        });

        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |s, cx| {
                s.set_profile_summary(
                    ProfileHeaderSummary {
                        name: "Standard".into(),
                        modified: false,
                        warning_count: 1,
                        initialization_warnings: vec!["GNUbg not found".into()],
                        profiles: vec!["Standard".into(), "Tournament".into()],
                    },
                    cx,
                );
            });
            window.render_frame(cx);

            // Open Help popover in German locale and verify it anchors right-aligned to the Help trigger.
            let help_trigger_bounds = window.find("header-help-button").bounds();
            window.click("header-help-button", cx);
            window.render_frame(cx);
            let help_popover_bounds = window.find("header-help-popover").bounds();
            assert!(
                (help_popover_bounds.right() - help_trigger_bounds.right()).abs() < px(16.0),
                "Help popover right edge {:?} should anchor to trigger right edge {:?}",
                help_popover_bounds.right(),
                help_trigger_bounds.right()
            );

            // Open Profile popover in German locale and verify it anchors right-aligned to the Profile trigger.
            let profile_trigger_bounds = window.find("header-profile-selector").bounds();
            window.click("header-profile-selector", cx);
            window.render_frame(cx);
            let profile_popover_bounds = window.find("header-profile-popover").bounds();
            assert!(
                (profile_popover_bounds.right() - profile_trigger_bounds.right()).abs() < px(16.0),
                "Profile popover right edge {:?} should anchor to trigger right edge {:?}",
                profile_popover_bounds.right(),
                profile_trigger_bounds.right()
            );
        })
        .expect("header popover alignment test");
    }

    #[gpui_kit::test]
    async fn backup_restore_reset_clears_selection_shows_notice_syncs_title_and_reloads_config(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::local_state::WorkspaceSelection;
        use gpui_kit::{WindowOptions, test::TestWindowExt};
        use uuid::Uuid;

        let dir = tempfile::tempdir().expect("tempdir");
        let persist_path = dir.path().join("ui-state.json");
        let stale_match = Uuid::new_v4();
        let stale_pos = Uuid::new_v4();
        let stale_session = Uuid::new_v4();

        let initial_state = LocalUiState {
            workspace_selection: Some(WorkspaceSelection {
                match_id: stale_match,
                game_no: 2,
                position_id: Some(stale_pos),
                ply: Some(9),
                decision_no: Some(3),
            }),
            play_session_id: Some(stale_session),
            ..LocalUiState::default()
        };
        initial_state
            .save_atomic(&persist_path)
            .expect("save initial ui state");

        let path_for_shell = persist_path.clone();
        let (window, shell) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(initial_state, false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(Some(path_for_shell), window, cx))
            })
            .expect("open shell window")
        });

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.find("home-resume-analysis").visible(),
                "pre-restore Home screen should show Resume analysis button"
            );

            // Navigate to Extras so window title is non-Home and mount a workspace.
            shell.update(cx, |s, cx| {
                s.select_workspace(WorkspaceId::Extras, window, cx);
                s.push_notice(
                    AppNotice {
                        id: "stale-notice".into(),
                        kind: BannerKind::Info,
                        title: None,
                        message: "stale".into(),
                        dismissible: true,
                    },
                    cx,
                );
            });
            assert_eq!(shell.read(cx).last_window_title(), "NeonDojo — Extras");
            let before_reload_gen = shell.read(cx).config_load_generation();

            // Trigger backup_restore reset.
            shell.update(cx, |s, cx| {
                s.trigger_app_reset("backup_restore", window, cx);
            });
            window.render_frame(cx);

            // 1. Confirmation notice is pushed and visible while stale notices are cleared.
            let notices = shell.read(cx).notices();
            assert_eq!(notices.len(), 1);
            assert_eq!(notices[0].id.as_ref(), "backup-restored");
            assert_eq!(notices[0].kind, BannerKind::Success);
            assert!(
                window.find("app-notice-backup-restored").visible(),
                "restore confirmation banner must be visible on Home"
            );

            // 2. Stale workspace_selection and play_session_id cleared so Home has no stale Resume button.
            let local = cx.global::<LocalUiState>();
            assert_eq!(local.workspace_selection, None);
            assert_eq!(local.play_session_id, None);
            assert!(
                window.try_find("home-resume-analysis").is_none(),
                "Home Resume analysis button must disappear after backup restore"
            );

            // 3. Window title synced back to Home ("NeonDojo") and configuration reload triggered.
            assert_eq!(shell.read(cx).active_view(), AppView::Home);
            assert_eq!(shell.read(cx).last_window_title(), "NeonDojo");
            assert_eq!(
                shell.read(cx).config_load_generation(),
                before_reload_gen + 1,
                "backup restore reset must re-trigger load_initial_configuration"
            );
        })
        .expect("backup restore reset test");

        // Persisted LocalUiState must also reflect the cleared selection/session.
        LocalUiState::flush_pending_saves();
        let persisted = LocalUiState::load_or_default(&persist_path);
        assert_eq!(persisted.workspace_selection, None);
        assert_eq!(persisted.play_session_id, None);
    }

    #[gpui_kit::test]
    async fn restore_watch_triggers_out_of_band_reset_and_deduplicates_self_restore(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::workspaces::analysis::state::NoteTargetKey;
        use gpui_kit::{WindowOptions, test::TestWindowExt};
        use neondojo::annotations::AnnotationKind;

        let (window, shell) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .expect("open shell window")
        });

        let (tx, rx) = tokio::sync::watch::channel(());
        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |s, cx| {
                s.watch_database_restores(rx, false, window, cx);
            });
        })
        .expect("attach restore watch");

        // 1. Self-triggered in-app restore: finish(true) + trigger_app_reset, then PG NOTIFY arrives.
        cx.update_window(window, |_, window, cx| {
            let guard = cx
                .global::<DesktopAppContext>()
                .restore_sync
                .begin_in_app_restore();
            assert!(guard.finish(true));
            shell.update(cx, |s, cx| {
                s.trigger_app_reset("backup_restore", window, cx);
            });
        })
        .expect("self restore");

        tx.send_replace(());
        cx.run_until_parked();

        cx.update(|cx| {
            assert_eq!(
                shell.read(cx).reset_generation(),
                1,
                "self-triggered PG NOTIFY must be deduplicated and not double-reset"
            );
        });

        let target_id = uuid::Uuid::new_v4();
        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |s, cx| {
                s.select_workspace(WorkspaceId::Analysis, window, cx);
                let analysis = s.analysis_workspace().unwrap();
                analysis
                    .read(cx)
                    .notes_drafts
                    .clone()
                    .update(cx, |drafts, _| {
                        drafts
                            .ensure_entry(NoteTargetKey {
                                kind: AnnotationKind::Position,
                                target_id,
                            })
                            .set_comment("Save this unsaved draft".into())
                            .unwrap();
                    });
            });
        })
        .unwrap();

        // An external restore is already committed when the notification arrives.
        tx.send_replace(());
        cx.run_until_parked();

        cx.update_window(window, |_, window, cx| {
            assert_eq!(
                shell.read(cx).reset_generation(),
                2,
                "out-of-band PG NOTIFY must trigger a shell reset"
            );
            assert!(
                shell
                    .read(cx)
                    .notices()
                    .iter()
                    .any(|n| n.id.as_ref() == "backup-restored")
            );
            assert!(shell.read(cx).analysis_workspace().is_none());
            window.render_frame(cx);
            assert!(window.find("restore-recovered-notes").visible());
            shell.update(cx, |shell, cx| shell.copy_recovered_notes(cx));
            assert_eq!(
                cx.read_from_clipboard().and_then(|item| item.text()),
                Some(format!("Position {target_id}\n\nSave this unsaved draft"))
            );
        })
        .unwrap();
    }

    /// The macOS menu enables an item when its action has a handler, so Find
    /// and Reset Pane Widths must have none where they do nothing.
    #[gpui_kit::test]
    async fn find_and_reset_pane_widths_are_available_only_where_they_act(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{WindowOptions, test::TestWindowExt};

        let (window, shell) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .expect("open shell window")
        });
        let views = std::iter::once(None).chain(
            [
                WorkspaceId::Library,
                WorkspaceId::Extras,
                WorkspaceId::Analysis,
                WorkspaceId::Players,
                WorkspaceId::Play,
            ]
            .map(Some),
        );
        for view in views {
            cx.update_window(window, |_, window, cx| {
                if let Some(id) = view {
                    shell.update(cx, |shell, cx| shell.select_workspace(id, window, cx));
                }
                let focus = shell.read(cx).focus_handle(cx);
                focus.focus(window, cx);
                window.render_frame(cx);
                // The test platform has no active window, so ask the window
                // that menu validation would ask on macOS.
                assert_eq!(
                    window.is_action_available(&FocusSearch, cx),
                    view.is_some_and(WorkspaceId::has_search),
                    "Find in {view:?}"
                );
                assert_eq!(
                    window.is_action_available(&ResetPaneWidths, cx),
                    view.is_some_and(WorkspaceId::has_resizable_panes),
                    "Reset pane widths in {view:?}"
                );
            })
            .expect("switch view");
            cx.run_until_parked();
        }
    }

    #[gpui_kit::test]
    fn palette_hides_and_refuses_commands_on_welcome_with_a_retained_match(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{WindowOptions, test::TestWindowExt};
        let (window, shell) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            shell.update(cx, |shell, cx| {
                shell.select_workspace(WorkspaceId::Analysis, window, cx);
                shell.has_open_match = true;
                shell.analysis_workspace().unwrap().update(cx, |ws, cx| {
                    ws.match_id = Some(uuid::Uuid::new_v4());
                    ws.current_game_no = Some(1);
                    ws.open_welcome_drop(cx);
                });
                shell.go_home(window, cx);
                shell.open_command_palette(window, cx);
            });
            window.render_frame(cx);
            let palette = shell.read(cx).active_command_palette().unwrap().clone();
            let command = palette.read(cx).command_state().clone();
            command.update(cx, |state, cx| state.set_query("Analyze game", window, cx));
            window.render_frame(cx);
            assert_eq!(command.read(cx).matched_count(), 0);
            window.close_dialog(cx);
            shell.update(cx, |s, cx| {
                s.execute_palette_command(PaletteCommand::AnalyzeGame, window, cx)
            });
            assert_eq!(shell.read(cx).active_view(), AppView::Home);
        })
        .unwrap();
    }

    /// Every menu item the menu marks disabled has no handler on the dispatch
    /// path, because macOS enables an item whenever its action has one. The
    /// state-gated items also stay available where the menu enables them.
    #[gpui_kit::test]
    async fn disabled_menu_items_have_no_available_action(cx: &mut gpui_kit::TestAppContext) {
        use crate::keybindings::build_app_menus;
        use gpui_kit::{Action, Menu, MenuItem, WindowOptions, test::TestWindowExt};

        fn action_items(menus: &[Menu], out: &mut Vec<(String, Box<dyn Action>, bool)>) {
            for menu in menus {
                for item in &menu.items {
                    match item {
                        MenuItem::Action {
                            name,
                            action,
                            disabled,
                            ..
                        } => out.push((name.to_string(), action.boxed_clone(), *disabled)),
                        MenuItem::Submenu(sub) => action_items(std::slice::from_ref(sub), out),
                        _ => {}
                    }
                }
            }
        }

        #[derive(Debug, Clone, Copy)]
        enum Scenario {
            Home,
            Library,
            AnalysisWelcome,
            AnalysisMatch,
            AnalysisMatchBehindWelcome,
            ProfileModified,
        }

        let gated: [Box<dyn Action>; 11] = [
            Box::new(CopyPositionId),
            Box::new(AnalyzeGame),
            Box::new(AnalyzeMatch),
            Box::new(PrevPosition),
            Box::new(NextPosition),
            Box::new(PrevError),
            Box::new(NextError),
            Box::new(ToggleDiceEquity),
            Box::new(RolloutChecker),
            Box::new(RolloutCube),
            Box::new(ShowProfileChanges),
        ];

        let (window, shell) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .expect("open shell window")
        });

        for scenario in [
            Scenario::Home,
            Scenario::Library,
            Scenario::AnalysisWelcome,
            Scenario::AnalysisMatch,
            Scenario::AnalysisMatchBehindWelcome,
            Scenario::ProfileModified,
        ] {
            cx.update_window(window, |_, window, cx| {
                let view = match scenario {
                    Scenario::Home | Scenario::ProfileModified => None,
                    Scenario::Library => Some(WorkspaceId::Library),
                    _ => Some(WorkspaceId::Analysis),
                };
                shell.update(cx, |shell, cx| {
                    match view {
                        Some(id) => shell.select_workspace(id, window, cx),
                        None => shell.go_home(window, cx),
                    }
                    shell.set_profile_summary(
                        ProfileHeaderSummary {
                            modified: matches!(scenario, Scenario::ProfileModified),
                            ..ProfileHeaderSummary::default()
                        },
                        cx,
                    );
                });
                if view == Some(WorkspaceId::Analysis) {
                    let analysis = shell.read(cx).analysis_workspace().expect("analysis");
                    analysis.update(cx, |ws, cx| {
                        ws.match_id = matches!(
                            scenario,
                            Scenario::AnalysisMatch | Scenario::AnalysisMatchBehindWelcome
                        )
                        .then(uuid::Uuid::new_v4);
                        ws.welcome_mode = !matches!(scenario, Scenario::AnalysisMatch);
                        cx.notify();
                    });
                }
                window.render_frame(cx);

                let mut items = Vec::new();
                action_items(&build_app_menus(&shell.read(cx).menu_state(cx)), &mut items);
                let enabled = |wanted: &dyn Action| {
                    items
                        .iter()
                        .any(|(_, action, disabled)| !disabled && action.partial_eq(wanted))
                };
                // Guard against a vacuous pass: the gated items are enabled exactly here.
                assert_eq!(
                    enabled(&AnalyzeGame),
                    matches!(scenario, Scenario::AnalysisMatch),
                    "Analyze Game in {scenario:?}"
                );
                assert_eq!(
                    enabled(&ShowProfileChanges),
                    matches!(scenario, Scenario::ProfileModified),
                    "Show Changes in {scenario:?}"
                );

                // Ask from the shell and, in Analysis, from inside the workspace.
                let mut focus_targets = vec![shell.read(cx).focus_handle(cx)];
                if let Some(analysis) = shell.read(cx).analysis_workspace()
                    && view == Some(WorkspaceId::Analysis)
                {
                    focus_targets.push(analysis.read(cx).focus_handle(cx));
                }
                for focus in focus_targets {
                    focus.focus(window, cx);
                    window.render_frame(cx);
                    for (name, action, disabled) in &items {
                        let available = window.is_action_available(action.as_ref(), cx);
                        if *disabled {
                            assert!(
                                !available,
                                "{name} is disabled but available in {scenario:?}"
                            );
                        } else if gated.iter().any(|g| g.partial_eq(action.as_ref())) {
                            assert!(
                                available,
                                "{name} is enabled but unavailable in {scenario:?}"
                            );
                        }
                    }
                }
            })
            .expect("check menu availability");
            cx.run_until_parked();
        }
    }

    #[gpui_kit::test]
    async fn open_about_and_open_diagnostics_route_to_distinct_modals_with_privacy_safe_report(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{WindowOptions, test::TestWindowExt};
        use neondojo::domain_error::DomainError;
        use uuid::Uuid;

        crate::diagnostics::clear_last_domain_error();
        let session_id = Uuid::new_v4();
        let bulk_job_id = Uuid::new_v4();
        let mut state = LocalUiState {
            play_session_id: Some(session_id),
            ..LocalUiState::default()
        };
        state.library.bulk_analysis_jobs.insert(bulk_job_id, None);

        let (window, shell) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(state, false, cx);
            cx.update_global::<DesktopAppContext, _>(|ctx, _| {
                ctx.set_failed("could not open /test/library.sqlite3");
            });
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AppShell::new(None, window, cx))
            })
            .expect("open shell window")
        });

        // Record a DomainError whose raw message contains sensitive player/match text.
        let sensitive_err = DomainError::new(
            neondojo::domain_error::ErrorKind::Conflict,
            neondojo::domain_error::ErrorBody {
                error: "Match PrivateMatchTitle between AliceSensitive and BobSensitive".into(),
                code: Some("restore_in_progress".into()),
                issues: None,
            },
        );
        crate::diagnostics::record_domain_error(&sensitive_err);

        // Dispatch OpenAbout -> opens About modal, NOT Diagnostics.
        cx.update_window(window, |_, window, cx| {
            let focus = shell.read(cx).focus_handle(cx);
            focus.focus(window, cx);
            window.render_frame(cx);
            window.dispatch_action(Box::new(OpenAbout), cx);
        })
        .expect("dispatch OpenAbout");
        cx.run_until_parked();

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let expected_version = format_about_version(&shell.read(cx).version);
            assert!(window.has_active_dialog(cx));
            assert!(window.find("about-modal-body").visible());
            assert_eq!(
                window.find("about-modal-version").label(),
                Some(expected_version.as_str())
            );
            assert_eq!(
                window.find("about-modal-tagline").label(),
                Some(I18n::t(Locale::En, "app", "about.tagline"))
            );
            assert!(window.find("about-modal-copyright").visible());
            assert_eq!(
                window.find("about-modal-copyright").label(),
                Some(APP_COPYRIGHT)
            );
            assert!(window.find("about-modal-license").visible());
            assert_eq!(
                window.find("about-modal-license").label(),
                Some(APP_LICENSE)
            );
            assert!(window.find("version-info-view").visible());
            assert!(window.find("version-open-github").visible());
            assert!(window.find("version-check-gnubg").visible());
            assert!(window.find("version-details-toggle").visible());
            assert!(window.find("version-copy-btn").visible());
            // The count can change while About is open.
            shell.update(cx, |shell, _| shell.active_jobs = 3);
            window.click("version-copy-btn", cx);
            let copied = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap();
            let label = I18n::t(Locale::En, "version-info", "activeJobs");
            assert!(copied.contains(&format!("{label}: 3 [{bulk_job_id}]")));
            assert!(copied.contains(&session_id.to_string()));
            assert!(copied.contains("restore_in_progress"));
            assert!(!copied.contains("AliceSensitive"));
            assert!(window.try_find("version-details-content").is_none());
            window.click("version-details-toggle", cx);
            window.render_frame(cx);
            assert!(window.find("version-details-content").visible());
            assert!(window.try_find("diagnostics-modal-body").is_none());

            window.close_dialog(cx);
            let focus = shell.read(cx).focus_handle(cx);
            focus.focus(window, cx);
            window.render_frame(cx);

            // Dispatch OpenDiagnostics -> opens Diagnostics modal, NOT About.
            window.dispatch_action(Box::new(OpenDiagnostics), cx);
        })
        .expect("dispatch OpenDiagnostics");
        cx.run_until_parked();

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(window.find("diagnostics-modal-body").visible());
            assert!(window.try_find("about-modal-body").is_none());

            // Verify privacy-safe diagnostics snapshot formatting.
            let report = shell
                .read(cx)
                .build_diagnostics_snapshot(cx)
                .format_report(Locale::En);
            assert!(report.contains("could not open /test/library.sqlite3"));
            assert!(report.contains(&session_id.to_string()));
            assert!(report.contains(&bulk_job_id.to_string()));
            assert!(report.contains("Conflict (restore_in_progress)"));
            for forbidden in ["PrivateMatchTitle", "AliceSensitive", "BobSensitive"] {
                assert!(
                    !report.contains(forbidden),
                    "diagnostics report must not leak `{forbidden}`:\n{report}"
                );
            }
            // Clicking "Open Version Info" inside Diagnostics switches to the About modal.
            window.click("diagnostics-open-versions-btn", cx);
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(window.find("about-modal-body").visible());
            assert!(window.find("version-info-view").visible());
            assert!(window.try_find("diagnostics-modal-body").is_none());
        })
        .expect("about vs diagnostics modal routing test");
    }

    #[test]
    fn format_about_version_handles_present_and_empty_commits() {
        assert_eq!(
            format_about_version(&VersionInfo {
                release: "2.0.0",
                commit: "3acae3821984e382",
            }),
            "NeonDojo 2.0.0 (3acae38)"
        );
        assert_eq!(
            format_about_version(&VersionInfo {
                release: "2.0.0",
                commit: "",
            }),
            "NeonDojo 2.0.0"
        );
    }
}
