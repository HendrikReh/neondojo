//! Global keyboard actions, `KeyContext` predicates, key bindings, and native
//! macOS menu bar construction for NeonDojo.

use crate::shell::WorkspaceId;
use crate::theme::{NeonPaletteId, ThemeMode};
use gpui_kit::{App, KeyBinding, Menu, MenuItem, OsAction, SharedString, SystemMenuType, actions};
use neondojo_i18n::{I18n, Locale};

/// Key context identifiers matching NeonDojo's focus hierarchy.
pub const CTX_APP: &str = "NeonApp";
pub const CTX_PLAY: &str = "NeonPlay";
pub const CTX_PLAY_SETUP: &str = "NeonPlaySetup";
pub const CTX_ANALYSIS: &str = "NeonAnalysis";
pub const CTX_PLAYERS: &str = "NeonPlayers";
pub const CTX_POSITIONS: &str = "NeonPositions";
pub const CTX_LIBRARY: &str = "NeonLibrary";
pub const CTX_STUDY_EXERCISE: &str = "NeonStudyExercise";
pub const CTX_BOARD_REVIEW: &str = "NeonBoardReview";
pub const CTX_MODAL: &str = "NeonModal";
pub const CTX_TEXT_NAV: &str = "NeonTextNav";
pub const CTX_ACTION_BUTTON: &str = "NeonActionButton";
pub const CTX_SPLITTER: &str = "NeonSplitter";
#[cfg(test)]
pub const CTX_TEXT_INPUT: &str = "Input";

actions!(
    neondojo,
    [
        // Application & Shell
        Quit,
        Hide,
        HideOthers,
        ShowAll,
        NewWindow,
        OpenSettings,
        OpenAbout,
        GoHome,
        SelectWorkspacePlay,
        SelectWorkspaceAnalysis,
        SelectWorkspaceStudy,
        SelectWorkspacePositions,
        SelectWorkspaceLibrary,
        SelectWorkspacePlayers,
        SelectWorkspaceExtras,
        // File & Library
        ImportMatchFiles,
        ImportMatchFolder,
        ExportCurrentMatch,
        NewPlayMatch,
        OpenDatabaseBackup,
        OpenLibraryFile,
        // Standard macOS Edit actions
        Undo,
        Redo,
        Cut,
        Copy,
        Paste,
        SelectAll,
        CopyPositionId,
        FocusSearch,
        // View & Appearance
        OpenCommandPalette,
        ResetPaneWidths,
        SetPaletteGraphite,
        SetPaletteClub,
        SetPalettePaper,
        SetPaletteOcean,
        SetPaletteLeonie,
        SetModeLight,
        SetModeDark,
        SetModeSystem,
        // Window
        CloseWindow,
        MinimizeWindow,
        ZoomWindow,
        // Profile
        ShowProfileChanges,
        ManageProfiles,
        // Analysis
        PrevPosition,
        NextPosition,
        NextError,
        PrevError,
        AnalyzeGame,
        AnalyzeMatch,
        ToggleDiceEquity,
        RolloutChecker,
        RolloutCube,
        CycleBoardViewMode,
        AnalysisTabReview,
        AnalysisTabStatistics,
        AnalysisTabNotes,
        AddToDeck,
        ToggleBookmark,
        SaveNote,
        // Board review
        ShowPosition,
        ShowPlayedMove,
        ShowBestMove,
        ShowInitialBoard,
        ShowFinalBoard,
        // Playing
        StartPlayMatch,
        PrimaryPlayStep,
        OfferDouble,
        RequestHint,
        UndoCheckerStep,
        ReturnToLiveGame,
        // Players
        PlayersTabProfile,
        PlayersTabStats,
        PlayersTabInsights,
        PlayersNavigateBack,
        PlayersNavigateForward,
        PlayersRefresh,
        // Positions
        PositionsTabSaved,
        PositionsTabDecisions,
        PositionsTabSimilar,
        PositionsRefresh,
        PositionsNewPosition,
        PositionsToggleBookmark,
        PositionsPractice,
        PositionsSimilar,
        PositionsPin,
        PositionsReturn,
        // Library
        LibraryRefresh,
        LibrarySelectPage,
        LibraryToggleInspector,
        LibraryRowPrev,
        LibraryRowNext,
        LibraryToggleRowSelection,
        LibraryOpenFocusedMatch,
        LibraryDismiss,
        // Study & Practice
        CubeNoDouble,
        CubeDouble,
        CubeTake,
        CubeDrop,
        ShowAnswer,
        CheckOrContinue,
        RateAgain,
        RateHard,
        RateGood,
        RateEasy,
        // Shared UI controls
        CloseModal,
        NavPrev,
        NavNext,
        NavFirst,
        NavLast,
        SplitterShrink,
        SplitterGrow,
        SplitterShrinkFast,
        SplitterGrowFast,
        SplitterMin,
        SplitterMax,
        SplitterReset,
        // Help
        OpenUserGuide,
        OpenNeonGammonManual,
        OpenDiagnostics,
    ]
);

/// Registers all global, workspace, review, modal, and control keybindings.
pub fn register_keybindings(cx: &mut App) {
    let play_ctx = Some("NeonPlay && !NeonPlaySetup && !Input && !NeonModal");
    let analysis_ctx = Some("NeonAnalysis && !Input && !NeonModal");
    let analysis_with_input_ctx = Some("NeonAnalysis && !NeonModal");
    let players_ctx = Some("NeonPlayers && !Input && !NeonModal");
    let positions_ctx = Some("NeonPositions && !Input && !NeonModal");
    let library_ctx = Some("NeonLibrary && !Input && !NeonModal");
    let study_ctx = Some("NeonStudyExercise && !Input");
    let review_ctx = Some("NeonBoardReview && !NeonAnalysis && !Input && !NeonModal");
    let modal_ctx = Some(CTX_MODAL);
    let nav_ctx = Some(CTX_TEXT_NAV);
    let splitter_ctx = Some(CTX_SPLITTER);

    cx.bind_keys([
        // Global app & navigation shortcuts (macOS standard Cmd modifiers)
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-0", GoHome, None),
        KeyBinding::new("cmd-1", SelectWorkspacePlay, None),
        KeyBinding::new("cmd-2", SelectWorkspaceAnalysis, None),
        KeyBinding::new("cmd-3", SelectWorkspaceStudy, None),
        KeyBinding::new("cmd-4", SelectWorkspacePositions, None),
        KeyBinding::new("cmd-5", SelectWorkspaceLibrary, None),
        KeyBinding::new("cmd-6", SelectWorkspacePlayers, None),
        KeyBinding::new("cmd-7", SelectWorkspaceExtras, None),
        KeyBinding::new("cmd-o", ImportMatchFiles, None),
        KeyBinding::new("cmd-shift-o", ImportMatchFolder, None),
        KeyBinding::new("cmd-n", NewPlayMatch, None),
        KeyBinding::new("cmd-shift-c", CopyPositionId, None),
        KeyBinding::new("cmd-f", FocusSearch, None),
        KeyBinding::new("cmd-k", OpenCommandPalette, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-m", MinimizeWindow, None),
        // Analysis shortcuts (outside text inputs and modals)
        KeyBinding::new("left", PrevPosition, analysis_ctx),
        KeyBinding::new("right", NextPosition, analysis_ctx),
        KeyBinding::new("e", NextError, analysis_ctx),
        KeyBinding::new("shift-e", PrevError, analysis_ctx),
        KeyBinding::new("v", CycleBoardViewMode, analysis_ctx),
        KeyBinding::new("space", CycleBoardViewMode, analysis_ctx),
        KeyBinding::new("[", ShowInitialBoard, analysis_ctx),
        KeyBinding::new("]", ShowFinalBoard, analysis_ctx),
        KeyBinding::new("1", ShowPosition, analysis_ctx),
        KeyBinding::new("2", ShowPlayedMove, analysis_ctx),
        KeyBinding::new("3", ShowBestMove, analysis_ctx),
        KeyBinding::new("alt-1", AnalysisTabReview, analysis_ctx),
        KeyBinding::new("alt-2", AnalysisTabStatistics, analysis_ctx),
        KeyBinding::new("alt-3", AnalysisTabNotes, analysis_ctx),
        KeyBinding::new("d", AddToDeck, analysis_ctx),
        KeyBinding::new("b", ToggleBookmark, analysis_ctx),
        KeyBinding::new("cmd-s", SaveNote, analysis_with_input_ctx),
        // Players shortcuts (outside text inputs and modals)
        KeyBinding::new("1", PlayersTabProfile, players_ctx),
        KeyBinding::new("2", PlayersTabStats, players_ctx),
        KeyBinding::new("3", PlayersTabInsights, players_ctx),
        KeyBinding::new("cmd-[", PlayersNavigateBack, players_ctx),
        KeyBinding::new("cmd-]", PlayersNavigateForward, players_ctx),
        KeyBinding::new("cmd-r", PlayersRefresh, players_ctx),
        KeyBinding::new("r", PlayersRefresh, players_ctx),
        // Positions shortcuts (outside text inputs and modals)
        KeyBinding::new("1", PositionsTabSaved, positions_ctx),
        KeyBinding::new("2", PositionsTabDecisions, positions_ctx),
        KeyBinding::new("3", PositionsTabSimilar, positions_ctx),
        KeyBinding::new("cmd-r", PositionsRefresh, positions_ctx),
        KeyBinding::new("r", PositionsRefresh, positions_ctx),
        KeyBinding::new("n", PositionsNewPosition, positions_ctx),
        KeyBinding::new("b", PositionsToggleBookmark, positions_ctx),
        KeyBinding::new("p", PositionsPractice, positions_ctx),
        KeyBinding::new("s", PositionsSimilar, positions_ctx),
        KeyBinding::new("c", PositionsPin, positions_ctx),
        KeyBinding::new("cmd-[", PositionsReturn, positions_ctx),
        // Library shortcuts (outside text inputs and modals)
        KeyBinding::new("j", LibraryRowNext, library_ctx),
        KeyBinding::new("down", LibraryRowNext, library_ctx),
        KeyBinding::new("k", LibraryRowPrev, library_ctx),
        KeyBinding::new("up", LibraryRowPrev, library_ctx),
        KeyBinding::new("space", LibraryToggleRowSelection, library_ctx),
        KeyBinding::new("enter", LibraryOpenFocusedMatch, library_ctx),
        KeyBinding::new("cmd-a", LibrarySelectPage, library_ctx),
        KeyBinding::new("cmd-r", LibraryRefresh, library_ctx),
        KeyBinding::new("r", LibraryRefresh, library_ctx),
        KeyBinding::new("i", LibraryToggleInspector, library_ctx),
        KeyBinding::new("escape", LibraryDismiss, library_ctx),
        // Board review (Play / Study) binds Left/Right; Analysis keeps Left/Right for Prev/Next Decision
        KeyBinding::new("left", ShowInitialBoard, review_ctx),
        KeyBinding::new("right", ShowFinalBoard, review_ctx),
        // Playing shortcuts
        KeyBinding::new("enter", PrimaryPlayStep, play_ctx),
        KeyBinding::new("cmd-enter", StartPlayMatch, Some(CTX_PLAY_SETUP)),
        KeyBinding::new("escape", ReturnToLiveGame, Some(CTX_PLAY_SETUP)),
        KeyBinding::new("d", OfferDouble, play_ctx),
        KeyBinding::new("h", RequestHint, play_ctx),
        KeyBinding::new("z", UndoCheckerStep, play_ctx),
        KeyBinding::new("escape", ReturnToLiveGame, play_ctx),
        // Study & Practice shortcuts (work both inline and inside practice modal)
        KeyBinding::new("n", CubeNoDouble, study_ctx),
        KeyBinding::new("d", CubeDouble, study_ctx),
        KeyBinding::new("t", CubeTake, study_ctx),
        KeyBinding::new("p", CubeDrop, study_ctx),
        KeyBinding::new("z", UndoCheckerStep, study_ctx),
        KeyBinding::new("a", ShowAnswer, study_ctx),
        KeyBinding::new("enter", CheckOrContinue, study_ctx),
        KeyBinding::new("1", RateAgain, study_ctx),
        KeyBinding::new("2", RateHard, study_ctx),
        KeyBinding::new("3", RateGood, study_ctx),
        KeyBinding::new("4", RateEasy, study_ctx),
        // Modal escape
        KeyBinding::new("escape", CloseModal, modal_ctx),
        // Let the focused button handle Return, including its normal key-up click.
        // Elsewhere in a dialog, GPUI Kit's default Confirm binding still applies,
        // and in Playing and Study Return still runs the primary step.
        KeyBinding::new(
            "enter",
            gpui_kit::NoAction {},
            Some("Dialog > NeonActionButton"),
        ),
        KeyBinding::new(
            "enter",
            gpui_kit::NoAction {},
            Some("NeonPlay > NeonActionButton"),
        ),
        KeyBinding::new(
            "enter",
            gpui_kit::NoAction {},
            Some("NeonStudyExercise > NeonActionButton"),
        ),
        KeyBinding::new(
            "enter",
            gpui_kit::NoAction {},
            Some("NeonLibrary > NeonActionButton"),
        ),
        // Roving text navigation
        KeyBinding::new("left", NavPrev, nav_ctx),
        KeyBinding::new("right", NavNext, nav_ctx),
        KeyBinding::new("up", NavPrev, nav_ctx),
        KeyBinding::new("down", NavNext, nav_ctx),
        KeyBinding::new("home", NavFirst, nav_ctx),
        KeyBinding::new("end", NavLast, nav_ctx),
        // Focusable pane splitters
        KeyBinding::new("left", SplitterShrink, splitter_ctx),
        KeyBinding::new("right", SplitterGrow, splitter_ctx),
        KeyBinding::new("shift-left", SplitterShrinkFast, splitter_ctx),
        KeyBinding::new("shift-right", SplitterGrowFast, splitter_ctx),
        KeyBinding::new("home", SplitterMin, splitter_ctx),
        KeyBinding::new("end", SplitterMax, splitter_ctx),
        KeyBinding::new("enter", SplitterReset, splitter_ctx),
    ]);
}

/// Snapshot used to populate checkmarks and dynamic localized labels in the macOS menu bar.
#[derive(Debug, Clone)]
pub struct MenuState {
    pub locale: Locale,
    pub active_profile_name: SharedString,
    pub profile_modified: bool,
    pub palette: NeonPaletteId,
    pub mode: ThemeMode,
    pub active_workspace_index: Option<usize>,
    pub has_open_match: bool,
    pub can_rollout_cube: bool,
    pub can_export_current_match: bool,
}

impl Default for MenuState {
    fn default() -> Self {
        Self {
            locale: Locale::DEFAULT,
            active_profile_name: SharedString::from("Standard"),
            profile_modified: false,
            palette: NeonPaletteId::Graphite,
            mode: ThemeMode::System,
            active_workspace_index: None,
            has_open_match: false,
            can_rollout_cube: false,
            can_export_current_match: false,
        }
    }
}

pub(crate) fn standard_edit_items(locale: Locale) -> Vec<MenuItem> {
    let menu = |key| I18n::t(locale, "app", key);
    vec![
        MenuItem::os_action(menu("menu.undo"), Undo, OsAction::Undo),
        MenuItem::os_action(menu("menu.redo"), Redo, OsAction::Redo),
        MenuItem::separator(),
        MenuItem::os_action(menu("menu.cut"), Cut, OsAction::Cut),
        MenuItem::os_action(menu("menu.copy"), Copy, OsAction::Copy),
        MenuItem::os_action(menu("menu.paste"), Paste, OsAction::Paste),
        MenuItem::os_action(menu("menu.selectAll"), SelectAll, OsAction::SelectAll),
    ]
}

/// Builds the full native macOS menu bar (`NeonDojo`, `File`, `Edit`, `View`,
/// `Profile`, `Analysis`, `Window`, `Help`) localized to `state.locale`.
pub fn build_app_menus(state: &MenuState) -> Vec<Menu> {
    let l = state.locale;
    let menu = |key| I18n::t(l, "app", key);
    let analysis_active = state.active_workspace_index == Some(1) && state.has_open_match;
    let workspace = state
        .active_workspace_index
        .and_then(|index| WorkspaceId::ALL.get(index).copied());
    let can_find = workspace.is_some_and(WorkspaceId::has_search);
    let can_reset_widths = workspace.is_some_and(WorkspaceId::has_resizable_panes);
    let profile_header = if state.profile_modified {
        format!(
            "{}: {} · {}",
            I18n::t(l, "profile", "active"),
            state.active_profile_name,
            I18n::t(l, "profile", "modified")
        )
    } else {
        format!(
            "{}: {}",
            I18n::t(l, "profile", "active"),
            state.active_profile_name
        )
    };

    vec![
        Menu {
            name: "NeonDojo".into(),
            items: vec![
                MenuItem::action(menu("menu.about"), OpenAbout),
                MenuItem::separator(),
                MenuItem::action(
                    format!("{}…", I18n::t(l, "settings", "title")),
                    OpenSettings,
                ),
                MenuItem::separator(),
                MenuItem::os_submenu(menu("menu.services"), SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action(menu("menu.hide"), Hide),
                MenuItem::action(menu("menu.hideOthers"), HideOthers),
                MenuItem::action(menu("menu.showAll"), ShowAll),
                MenuItem::separator(),
                MenuItem::action(menu("menu.quit"), Quit),
            ],
            disabled: false,
        },
        Menu {
            name: menu("menu.file").into(),
            items: vec![
                MenuItem::action(menu("menu.newWindow"), NewWindow),
                MenuItem::separator(),
                MenuItem::action(
                    format!("{}…", I18n::t(l, "app", "app.importPlain")),
                    ImportMatchFiles,
                ),
                MenuItem::action(menu("menu.importFolder"), ImportMatchFolder),
                MenuItem::action(menu("menu.exportMatch"), ExportCurrentMatch)
                    .disabled(!state.can_export_current_match),
                MenuItem::separator(),
                MenuItem::action(
                    format!("{}…", I18n::t(l, "workspace", "playComputer")),
                    NewPlayMatch,
                ),
                MenuItem::separator(),
                MenuItem::action(menu("menu.backup"), OpenDatabaseBackup),
                MenuItem::action(menu("menu.libraryFile"), OpenLibraryFile),
            ],
            disabled: false,
        },
        Menu {
            name: menu("menu.edit").into(),
            items: standard_edit_items(l)
                .into_iter()
                .chain([
                    MenuItem::separator(),
                    MenuItem::action(menu("menu.find"), FocusSearch).disabled(!can_find),
                    MenuItem::action(I18n::t(l, "app", "app.positionId"), CopyPositionId)
                        .disabled(!analysis_active),
                ])
                .collect(),
            disabled: false,
        },
        Menu {
            name: menu("menu.view").into(),
            items: vec![
                MenuItem::action(menu("menu.commandPalette"), OpenCommandPalette),
                MenuItem::separator(),
                MenuItem::action(I18n::t(l, "workspace", "homeTitle"), GoHome)
                    .checked(state.active_workspace_index.is_none()),
                MenuItem::separator(),
                MenuItem::action(I18n::t(l, "workspace", "play"), SelectWorkspacePlay)
                    .checked(state.active_workspace_index == Some(0)),
                MenuItem::action(I18n::t(l, "workspace", "analysis"), SelectWorkspaceAnalysis)
                    .checked(state.active_workspace_index == Some(1)),
                MenuItem::action(I18n::t(l, "workspace", "learning"), SelectWorkspaceStudy)
                    .checked(state.active_workspace_index == Some(2)),
                MenuItem::action(
                    I18n::t(l, "workspace", "positions"),
                    SelectWorkspacePositions,
                )
                .checked(state.active_workspace_index == Some(3)),
                MenuItem::action(I18n::t(l, "workspace", "database"), SelectWorkspaceLibrary)
                    .checked(state.active_workspace_index == Some(4)),
                MenuItem::action(I18n::t(l, "workspace", "players"), SelectWorkspacePlayers)
                    .checked(state.active_workspace_index == Some(5)),
                MenuItem::action(I18n::t(l, "workspace", "extras"), SelectWorkspaceExtras)
                    .checked(state.active_workspace_index == Some(6)),
                MenuItem::separator(),
                MenuItem::submenu(Menu {
                    name: I18n::t(l, "ui-appearance", "appearance").into(),
                    items: vec![
                        MenuItem::action(
                            I18n::t(l, "ui-appearance", "graphite"),
                            SetPaletteGraphite,
                        )
                        .checked(state.palette == NeonPaletteId::Graphite),
                        MenuItem::action(I18n::t(l, "ui-appearance", "club"), SetPaletteClub)
                            .checked(state.palette == NeonPaletteId::Club),
                        MenuItem::action(I18n::t(l, "ui-appearance", "paper"), SetPalettePaper)
                            .checked(state.palette == NeonPaletteId::Paper),
                        MenuItem::action(I18n::t(l, "ui-appearance", "ocean"), SetPaletteOcean)
                            .checked(state.palette == NeonPaletteId::Ocean),
                        MenuItem::action(I18n::t(l, "ui-appearance", "leonie"), SetPaletteLeonie)
                            .checked(state.palette == NeonPaletteId::Leonie),
                        MenuItem::separator(),
                        MenuItem::action(I18n::t(l, "ui-appearance", "light"), SetModeLight)
                            .checked(state.mode == ThemeMode::Light),
                        MenuItem::action(I18n::t(l, "ui-appearance", "dark"), SetModeDark)
                            .checked(state.mode == ThemeMode::Dark),
                        MenuItem::action(I18n::t(l, "ui-appearance", "system"), SetModeSystem)
                            .checked(state.mode == ThemeMode::System),
                    ],
                    disabled: false,
                }),
                MenuItem::action(menu("menu.resetWidths"), ResetPaneWidths)
                    .disabled(!can_reset_widths),
            ],
            disabled: false,
        },
        Menu {
            name: I18n::t(l, "profile", "profile").into(),
            items: vec![
                MenuItem::action(profile_header, ManageProfiles).checked(true),
                MenuItem::separator(),
                MenuItem::action(
                    format!("{}…", I18n::t(l, "profile", "showChanges")),
                    ShowProfileChanges,
                )
                .disabled(!state.profile_modified),
                MenuItem::action(
                    format!("{}…", I18n::t(l, "profile", "manage")),
                    ManageProfiles,
                ),
            ],
            disabled: false,
        },
        Menu {
            name: I18n::t(l, "workspace", "analysis").into(),
            items: vec![
                MenuItem::action(I18n::t(l, "app", "gameAnalysis.start"), AnalyzeGame)
                    .disabled(!analysis_active),
                MenuItem::action(
                    format!("{}…", I18n::t(l, "app", "gameAnalysis.scopeMatch")),
                    AnalyzeMatch,
                )
                .disabled(!analysis_active),
                MenuItem::separator(),
                MenuItem::action(I18n::t(l, "app", "app.previousMove"), PrevPosition)
                    .disabled(!analysis_active),
                MenuItem::action(I18n::t(l, "app", "app.nextMove"), NextPosition)
                    .disabled(!analysis_active),
                MenuItem::action(I18n::t(l, "board-review", "previousError"), PrevError)
                    .disabled(!analysis_active),
                MenuItem::action(I18n::t(l, "workspace", "nextError"), NextError)
                    .disabled(!analysis_active),
                MenuItem::separator(),
                MenuItem::action(I18n::t(l, "app", "analysis.diceEquity"), ToggleDiceEquity)
                    .disabled(!analysis_active),
                MenuItem::separator(),
                MenuItem::action(I18n::t(l, "rollouts", "checker"), RolloutChecker)
                    .disabled(!analysis_active),
                MenuItem::action(I18n::t(l, "rollouts", "cube"), RolloutCube)
                    .disabled(!analysis_active || !state.can_rollout_cube),
            ],
            disabled: false,
        },
        Menu {
            name: menu("menu.window").into(),
            items: vec![
                MenuItem::action(menu("menu.closeWindow"), CloseWindow),
                MenuItem::action(menu("menu.minimize"), MinimizeWindow),
                MenuItem::action(menu("menu.zoom"), ZoomWindow),
            ],
            disabled: false,
        },
        Menu {
            name: I18n::t(l, "app", "app.help").into(),
            items: vec![
                MenuItem::action(
                    format!("{} ↗", I18n::t(l, "app", "app.neondojoManual")),
                    OpenUserGuide,
                ),
                MenuItem::action(
                    format!("{} ↗", I18n::t(l, "app", "app.neongammonManual")),
                    OpenNeonGammonManual,
                ),
                MenuItem::separator(),
                MenuItem::action(menu("menu.diagnostics"), OpenDiagnostics),
            ],
            disabled: false,
        },
    ]
}

/// Installs NeonDojo's native menu bar on the GPUI application.
pub fn install_app_menus(cx: &mut App, state: &MenuState) {
    cx.set_menus(build_app_menus(state));
    // GPUI registers the system window list only for a menu literally titled "Window".
    #[cfg(target_os = "macos")]
    if state.locale == Locale::De
        && !cx.is_test()
        && let Some(mtm) = objc2::MainThreadMarker::new()
    {
        let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
        let title =
            objc2_foundation::NSString::from_str(I18n::t(state.locale, "app", "menu.window"));
        if let Some(menu) = app
            .mainMenu()
            .and_then(|bar| bar.itemWithTitle(&title))
            .and_then(|item| item.submenu())
        {
            app.setWindowsMenu(Some(&menu));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_and_window_menus_follow_the_selected_language() {
        for (locale, file, import, backup, window_menu, close_win, minimize, zoom) in [
            (
                Locale::De,
                "Ablage",
                "Match-Ordner importieren…",
                "Datenbank sichern…",
                "Fenster",
                "Fenster schließen",
                "Im Dock ablegen",
                "Zoomen",
            ),
            (
                Locale::En,
                "File",
                "Import Match Folder…",
                "Database Backup…",
                "Window",
                "Close Window",
                "Minimize",
                "Zoom",
            ),
        ] {
            let menus = build_app_menus(&MenuState {
                locale,
                ..Default::default()
            });
            let menu = menus
                .iter()
                .find(|m| m.name.as_ref() == file)
                .expect("localized File menu");
            for label in [import, backup] {
                assert!(menu.items.iter().any(
                    |item| matches!(item, MenuItem::Action { name, .. } if name.as_ref() == label)
                ));
            }
            let win_menu = menus
                .iter()
                .find(|m| m.name.as_ref() == window_menu)
                .expect("localized Window menu");
            for label in [close_win, minimize, zoom] {
                assert!(win_menu.items.iter().any(
                    |item| matches!(item, MenuItem::Action { name, .. } if name.as_ref() == label)
                ));
            }
        }
    }

    #[test]
    fn file_menu_opens_the_library_file_sheet_in_both_languages() {
        for (locale, label) in [
            (Locale::De, "Bibliotheksdatei…"),
            (Locale::En, "Library File…"),
        ] {
            let menus = build_app_menus(&MenuState {
                locale,
                ..Default::default()
            });
            let file = menus
                .iter()
                .find(|menu| menu.name.as_ref() == I18n::t(locale, "app", "menu.file"))
                .unwrap();
            assert!(file.items.iter().any(|item| matches!(item,
                MenuItem::Action { name, action, disabled, .. }
                    if name.as_ref() == label && !*disabled
                        && action.as_any().is::<OpenLibraryFile>())));
        }
    }

    #[test]
    fn file_menu_reflects_current_match_export_availability_in_both_languages() {
        for (locale, title) in [
            (Locale::De, "Aktuelles Match exportieren…"),
            (Locale::En, "Export Current Match…"),
        ] {
            for available in [false, true] {
                let menus = build_app_menus(&MenuState {
                    locale,
                    can_export_current_match: available,
                    ..Default::default()
                });
                let file = menus
                    .iter()
                    .find(|menu| menu.name.as_ref() == I18n::t(locale, "app", "menu.file"))
                    .unwrap();
                assert!(file.items.iter().any(|item| matches!(item, MenuItem::Action {name, disabled, ..} if name.as_ref() == title && *disabled != available)));
            }
        }
    }

    #[test]
    fn analysis_menu_is_only_enabled_when_analysis_workspace_is_active_with_open_match() {
        let off_workspace = build_app_menus(&MenuState {
            active_workspace_index: Some(4), // Library, not Analysis
            has_open_match: true,
            ..Default::default()
        });
        let analysis_menu = off_workspace
            .iter()
            .find(|m| m.name.as_ref() == "Analysis")
            .expect("Analysis menu");
        assert!(analysis_menu.items.iter().all(|item| match item {
            MenuItem::Action { disabled, .. } => *disabled,
            _ => true,
        }));

        let on_analysis = build_app_menus(&MenuState {
            active_workspace_index: Some(1),
            has_open_match: true,
            ..Default::default()
        });
        let analysis_menu = on_analysis
            .iter()
            .find(|m| m.name.as_ref() == "Analysis")
            .expect("Analysis menu");
        assert!(analysis_menu.items.iter().any(|item| match item {
            MenuItem::Action { disabled, .. } => !*disabled,
            _ => false,
        }));
    }

    #[test]
    fn cube_rollout_menu_requires_an_eligible_decision() {
        for available in [false, true] {
            let menus = build_app_menus(&MenuState {
                active_workspace_index: Some(1),
                has_open_match: true,
                can_rollout_cube: available,
                ..Default::default()
            });
            assert_eq!(
                enabled(
                    &menus,
                    "Analysis",
                    I18n::t(Locale::DEFAULT, "rollouts", "cube")
                ),
                available
            );
        }
    }

    #[test]
    fn native_menu_bar_contains_all_eight_top_level_menus() {
        let menus = build_app_menus(&MenuState::default());
        let names: Vec<&str> = menus.iter().map(|m| m.name.as_ref()).collect();
        assert_eq!(
            names,
            vec![
                "NeonDojo", "File", "Edit", "View", "Profile", "Analysis", "Window", "Help"
            ]
        );
    }

    #[test]
    fn about_and_help_diagnostics_route_to_distinct_actions() {
        for locale in [Locale::En, Locale::De] {
            let menus = build_app_menus(&MenuState {
                locale,
                ..Default::default()
            });
            let app_menu = menus
                .iter()
                .find(|m| m.name.as_ref() == "NeonDojo")
                .expect("NeonDojo app menu");
            let about_label = I18n::t(locale, "app", "menu.about");
            let about_item = app_menu
                .items
                .iter()
                .find_map(|item| match item {
                    MenuItem::Action { name, action, .. } if name.as_ref() == about_label => {
                        Some(action.as_ref())
                    }
                    _ => None,
                })
                .expect("About menu item");
            assert!(
                about_item.as_any().is::<OpenAbout>(),
                "About menu must dispatch OpenAbout"
            );

            let help_menu = menus
                .iter()
                .find(|m| m.name.as_ref() == I18n::t(locale, "app", "app.help"))
                .expect("Help menu");
            let diag_label = I18n::t(locale, "app", "menu.diagnostics");
            let diag_item = help_menu
                .items
                .iter()
                .find_map(|item| match item {
                    MenuItem::Action { name, action, .. } if name.as_ref() == diag_label => {
                        Some(action.as_ref())
                    }
                    _ => None,
                })
                .expect("Help -> Diagnostics menu item");
            assert!(
                diag_item.as_any().is::<OpenDiagnostics>(),
                "Help -> Diagnostics must dispatch OpenDiagnostics, not OpenAbout"
            );
            assert!(!diag_item.as_any().is::<OpenAbout>());
        }
    }

    /// Whether the named action item in the named menu is enabled.
    fn enabled(menus: &[Menu], menu: &str, item: &str) -> bool {
        menus
            .iter()
            .find(|m| m.name.as_ref() == menu)
            .and_then(|m| {
                m.items.iter().find_map(|i| match i {
                    MenuItem::Action { name, disabled, .. } if name.as_ref() == item => {
                        Some(!*disabled)
                    }
                    _ => None,
                })
            })
            .unwrap_or_else(|| panic!("{menu} -> {item}"))
    }

    #[test]
    fn find_and_reset_pane_widths_are_enabled_only_where_they_act() {
        let views = std::iter::once(None).chain(WorkspaceId::ALL.iter().copied().map(Some));
        for workspace in views {
            let menus = build_app_menus(&MenuState {
                locale: Locale::En,
                active_workspace_index: workspace.map(WorkspaceId::index),
                ..Default::default()
            });
            let searchable = matches!(
                workspace,
                Some(
                    WorkspaceId::Study
                        | WorkspaceId::Positions
                        | WorkspaceId::Library
                        | WorkspaceId::Players
                )
            );
            let resizable = matches!(
                workspace,
                Some(
                    WorkspaceId::Analysis
                        | WorkspaceId::Study
                        | WorkspaceId::Positions
                        | WorkspaceId::Library
                )
            );
            assert_eq!(
                enabled(&menus, "Edit", "Find…"),
                searchable,
                "{workspace:?}"
            );
            assert_eq!(
                enabled(&menus, "View", "Reset Pane Widths"),
                resizable,
                "{workspace:?}"
            );
        }
    }

    /// Return on a focused button clicks that button. Without a focused button,
    /// it still runs the workspace's primary step.
    #[gpui_kit::test]
    async fn return_on_a_focused_button_clicks_it_instead_of_the_workspace_step(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::ui::action_button::ActionButton;
        use gpui_kit::{
            AppContext, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement,
            Render, Styled, Window, WindowOptions, div, test::TestWindowExt,
        };
        use std::{cell::Cell, rc::Rc};

        struct Workspace {
            context: &'static str,
            focus: FocusHandle,
            steps: Rc<Cell<usize>>,
            clicks: Rc<Cell<usize>>,
        }
        impl Render for Workspace {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let (steps, more_steps, clicks) =
                    (self.steps.clone(), self.steps.clone(), self.clicks.clone());
                div()
                    .key_context(self.context)
                    .track_focus(&self.focus)
                    .size_full()
                    .on_action(move |_: &PrimaryPlayStep, _, _| steps.set(steps.get() + 1))
                    .on_action(move |_: &CheckOrContinue, _, _| {
                        more_steps.set(more_steps.get() + 1)
                    })
                    .child(
                        ActionButton::new("hint")
                            .label("Hint")
                            .on_click(move |_, _, _| clicks.set(clicks.get() + 1)),
                    )
            }
        }

        for context in [CTX_PLAY, CTX_STUDY_EXERCISE] {
            let steps = Rc::new(Cell::new(0));
            let clicks = Rc::new(Cell::new(0));
            let (window, workspace) = cx
                .update(|cx| {
                    gpui_kit::init(cx);
                    crate::configure_app(Default::default(), false, cx);
                    let (steps, clicks) = (steps.clone(), clicks.clone());
                    gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                        cx.new(|cx| Workspace {
                            context,
                            focus: cx.focus_handle(),
                            steps,
                            clicks,
                        })
                    })
                })
                .expect("open workspace test window");

            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.focus_next(cx);
                window.render_frame(cx);
                window.press("enter", cx);
                window.render_frame(cx);
            })
            .unwrap();
            assert_eq!(
                (clicks.get(), steps.get()),
                (1, 0),
                "{context}: Return on the focused button"
            );

            cx.update_window(window, |_, window, cx| {
                let focus = workspace.read(cx).focus.clone();
                window.focus(&focus, cx);
                window.render_frame(cx);
                window.press("enter", cx);
                window.render_frame(cx);
            })
            .unwrap();
            assert_eq!(
                (clicks.get(), steps.get()),
                (1, 1),
                "{context}: Return without a focused button"
            );
        }
    }

    #[gpui_kit::test]
    async fn players_shortcuts_dispatch_in_players_context_and_respect_input_guard(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{
            AppContext, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement,
            Render, Styled, Window, WindowOptions, div, test::TestWindowExt,
        };
        use std::{cell::RefCell, rc::Rc};

        struct PlayersHost {
            focus: FocusHandle,
            input_focus: FocusHandle,
            log: Rc<RefCell<Vec<&'static str>>>,
        }

        impl Render for PlayersHost {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let l1 = self.log.clone();
                let l2 = self.log.clone();
                let l3 = self.log.clone();
                let lb = self.log.clone();
                let lf = self.log.clone();
                let lr = self.log.clone();
                div()
                    .key_context(CTX_PLAYERS)
                    .track_focus(&self.focus)
                    .size_full()
                    .on_action(move |_: &PlayersTabProfile, _, _| l1.borrow_mut().push("profile"))
                    .on_action(move |_: &PlayersTabStats, _, _| l2.borrow_mut().push("stats"))
                    .on_action(move |_: &PlayersTabInsights, _, _| l3.borrow_mut().push("insights"))
                    .on_action(move |_: &PlayersNavigateBack, _, _| lb.borrow_mut().push("back"))
                    .on_action(move |_: &PlayersNavigateForward, _, _| {
                        lf.borrow_mut().push("forward")
                    })
                    .on_action(move |_: &PlayersRefresh, _, _| lr.borrow_mut().push("refresh"))
                    .child(
                        div()
                            .key_context(CTX_TEXT_INPUT)
                            .track_focus(&self.input_focus),
                    )
            }
        }

        let log = Rc::new(RefCell::new(Vec::new()));
        let (window, host) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                crate::configure_app(Default::default(), false, cx);
                let log = log.clone();
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                    cx.new(|cx| PlayersHost {
                        focus: cx.focus_handle(),
                        input_focus: cx.focus_handle(),
                        log,
                    })
                })
            })
            .expect("open players keybinding test window");

        cx.update_window(window, |_, window, cx| {
            let focus = host.read(cx).focus.clone();
            window.focus(&focus, cx);
            window.render_frame(cx);
            for key in ["1", "2", "3", "cmd-[", "cmd-]", "cmd-r", "r"] {
                window.press(key, cx);
            }
            // Inside Input context, players shortcuts must not fire.
            let input_focus = host.read(cx).input_focus.clone();
            window.focus(&input_focus, cx);
            window.render_frame(cx);
            for key in ["1", "2", "3", "r"] {
                window.press(key, cx);
            }
        })
        .unwrap();

        assert_eq!(
            *log.borrow(),
            vec![
                "profile", "stats", "insights", "back", "forward", "refresh", "refresh"
            ]
        );
    }

    #[gpui_kit::test]
    async fn library_shortcuts_dispatch_in_library_context_and_respect_input_guard(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{
            AppContext, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement,
            Render, Styled, Window, WindowOptions, div, test::TestWindowExt,
        };
        use std::{cell::RefCell, rc::Rc};

        struct LibraryHost {
            focus: FocusHandle,
            input_focus: FocusHandle,
            log: Rc<RefCell<Vec<&'static str>>>,
        }

        impl Render for LibraryHost {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let l1 = self.log.clone();
                let l2 = self.log.clone();
                let l3 = self.log.clone();
                let l4 = self.log.clone();
                let l5 = self.log.clone();
                let l6 = self.log.clone();
                let l7 = self.log.clone();
                let l8 = self.log.clone();
                div()
                    .key_context(CTX_LIBRARY)
                    .track_focus(&self.focus)
                    .size_full()
                    .on_action(move |_: &LibraryRowNext, _, _| l1.borrow_mut().push("next"))
                    .on_action(move |_: &LibraryRowPrev, _, _| l2.borrow_mut().push("prev"))
                    .on_action(move |_: &LibraryToggleRowSelection, _, _| {
                        l3.borrow_mut().push("toggle")
                    })
                    .on_action(move |_: &LibraryOpenFocusedMatch, _, _| {
                        l4.borrow_mut().push("open")
                    })
                    .on_action(move |_: &LibrarySelectPage, _, _| l5.borrow_mut().push("all"))
                    .on_action(move |_: &LibraryRefresh, _, _| l6.borrow_mut().push("refresh"))
                    .on_action(move |_: &LibraryToggleInspector, _, _| {
                        l7.borrow_mut().push("inspector")
                    })
                    .on_action(move |_: &LibraryDismiss, _, _| l8.borrow_mut().push("escape"))
                    .child(
                        div()
                            .key_context(CTX_TEXT_INPUT)
                            .track_focus(&self.input_focus),
                    )
            }
        }

        let log = Rc::new(RefCell::new(Vec::new()));
        let (window, host) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                crate::configure_app(Default::default(), false, cx);
                let log = log.clone();
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                    cx.new(|cx| LibraryHost {
                        focus: cx.focus_handle(),
                        input_focus: cx.focus_handle(),
                        log,
                    })
                })
            })
            .expect("open library keybinding test window");

        cx.update_window(window, |_, window, cx| {
            let focus = host.read(cx).focus.clone();
            window.focus(&focus, cx);
            window.render_frame(cx);
            for key in [
                "j", "down", "k", "up", "space", "enter", "cmd-a", "cmd-r", "r", "i", "escape",
            ] {
                window.press(key, cx);
            }
            // Inside Input context, library shortcuts must not fire.
            let input_focus = host.read(cx).input_focus.clone();
            window.focus(&input_focus, cx);
            window.render_frame(cx);
            for key in ["j", "k", "r", "i", "space"] {
                window.press(key, cx);
            }
        })
        .unwrap();

        assert_eq!(
            *log.borrow(),
            vec![
                "next",
                "next",
                "prev",
                "prev",
                "toggle",
                "open",
                "all",
                "refresh",
                "refresh",
                "inspector",
                "escape",
            ]
        );
    }
}
