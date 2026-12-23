//! Keyboard-driven `⌘K` Command Palette built on `gpui_kit::component::command`.
//!
//! Surfaces instant workspace jumps (Home + all 7 workspaces), Settings, File &
//! Search actions, Appearance palettes/modes, and open-match Analysis commands.

use crate::events::PlayersTab;
use crate::i18n::{UiText, current_locale};
use crate::shell::{AppShell, WorkspaceId};
use crate::theme::{NeonPaletteId, NeonTheme, NeonTypographyExt, ThemeMode};
use crate::ui::modal::{ModalConfig, ModalSize, open_modal_dialog};
use crate::workspaces::positions::PositionsSubView;
use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    Styled, TestSupportExt, Window,
    base::StyledExt,
    component::{
        IndexPath, WindowExt,
        command::{Command, CommandGroup, CommandItem, CommandState},
    },
    div, px,
};
use neondojo_i18n::{I18n, Locale};

/// Semantic command executed when the user confirms a Command Palette row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteCommand {
    GoHome,
    Workspace(WorkspaceId),
    OpenSettings,
    ImportMatchFiles,
    ImportMatchFolder,
    NewPlayMatch,
    OpenDatabaseBackup,
    OpenLibraryFile,
    FocusSearch,
    SetPalette(NeonPaletteId),
    SetMode(ThemeMode),
    AnalyzeGame,
    AnalyzeMatch,
    PrevPosition,
    NextPosition,
    PrevError,
    NextError,
    ToggleDiceEquity,
    RolloutChecker,
    RolloutCube,
    CopyPositionId,
    ResetPaneWidths,
    PlayersTab(PlayersTab),
    PlayersNavigateBack,
    PlayersNavigateForward,
    PlayersRefresh,
    PositionsSubView(PositionsSubView),
    PositionsNewPosition,
    PositionsRefresh,
    LibraryRefresh,
    LibraryToggleInspector,
}

struct PaletteEntry {
    label: String,
    keywords: Vec<&'static str>,
    command: PaletteCommand,
    checked: bool,
}

struct PaletteSection {
    heading: String,
    entries: Vec<PaletteEntry>,
}

fn build_palette_sections(
    locale: Locale,
    active_workspace: Option<WorkspaceId>,
    current_palette: NeonPaletteId,
    current_mode: ThemeMode,
    has_open_match: bool,
) -> Vec<PaletteSection> {
    let mut nav_entries = vec![
        PaletteEntry {
            label: I18n::t(locale, "workspace", "homeTitle").to_owned(),
            keywords: vec!["home", "start", "welcome"],
            command: PaletteCommand::GoHome,
            checked: active_workspace.is_none(),
        },
        PaletteEntry {
            label: I18n::t(locale, "workspace", "play").to_owned(),
            keywords: vec!["play", "spielen", "bot", "match"],
            command: PaletteCommand::Workspace(WorkspaceId::Play),
            checked: active_workspace == Some(WorkspaceId::Play),
        },
        PaletteEntry {
            label: I18n::t(locale, "workspace", "analysis").to_owned(),
            keywords: vec!["analysis", "analyse", "match", "review"],
            command: PaletteCommand::Workspace(WorkspaceId::Analysis),
            checked: active_workspace == Some(WorkspaceId::Analysis),
        },
        PaletteEntry {
            label: I18n::t(locale, "workspace", "learning").to_owned(),
            keywords: vec!["study", "lernen", "flashcards", "fsrs", "cards", "decks"],
            command: PaletteCommand::Workspace(WorkspaceId::Study),
            checked: active_workspace == Some(WorkspaceId::Study),
        },
        PaletteEntry {
            label: I18n::t(locale, "workspace", "positions").to_owned(),
            keywords: vec!["positions", "positionen", "decisions", "similar", "saved"],
            command: PaletteCommand::Workspace(WorkspaceId::Positions),
            checked: active_workspace == Some(WorkspaceId::Positions),
        },
        PaletteEntry {
            label: I18n::t(locale, "workspace", "database").to_owned(),
            keywords: vec!["library", "database", "datenbank", "matches", "import"],
            command: PaletteCommand::Workspace(WorkspaceId::Library),
            checked: active_workspace == Some(WorkspaceId::Library),
        },
        PaletteEntry {
            label: I18n::t(locale, "workspace", "players").to_owned(),
            keywords: vec!["players", "spieler", "profiles", "pr", "directory"],
            command: PaletteCommand::Workspace(WorkspaceId::Players),
            checked: active_workspace == Some(WorkspaceId::Players),
        },
        PaletteEntry {
            label: I18n::t(locale, "workspace", "extras").to_owned(),
            keywords: vec!["extras", "benchmark", "backup", "engine", "duel"],
            command: PaletteCommand::Workspace(WorkspaceId::Extras),
            checked: active_workspace == Some(WorkspaceId::Extras),
        },
    ];

    if active_workspace.is_some_and(WorkspaceId::has_resizable_panes) {
        nav_entries.push(PaletteEntry {
            label: I18n::t(locale, "app", "menu.resetWidths").to_owned(),
            keywords: vec!["reset", "pane", "width", "layout", "spalten"],
            command: PaletteCommand::ResetPaneWidths,
            checked: false,
        });
    }

    let mut action_entries = vec![
        PaletteEntry {
            label: I18n::t(locale, "settings", "title").to_owned(),
            keywords: vec!["settings", "einstellungen", "preferences", "engines"],
            command: PaletteCommand::OpenSettings,
            checked: false,
        },
        PaletteEntry {
            label: I18n::t(locale, "app", "app.importPlain").to_owned(),
            keywords: vec!["import", "file", "xg", "sgf", "mat"],
            command: PaletteCommand::ImportMatchFiles,
            checked: false,
        },
        PaletteEntry {
            label: I18n::t(locale, "app", "menu.importFolder").to_owned(),
            keywords: vec!["import", "folder", "ordner", "batch"],
            command: PaletteCommand::ImportMatchFolder,
            checked: false,
        },
        PaletteEntry {
            label: I18n::t(locale, "workspace", "playComputer").to_owned(),
            keywords: vec!["new", "play", "bot", "computer", "match"],
            command: PaletteCommand::NewPlayMatch,
            checked: false,
        },
        PaletteEntry {
            label: I18n::t(locale, "app", "menu.backup").to_owned(),
            keywords: vec!["backup", "sicherung", "restore", "database"],
            command: PaletteCommand::OpenDatabaseBackup,
            checked: false,
        },
        PaletteEntry {
            label: I18n::t(locale, "app", "menu.libraryFile").to_owned(),
            keywords: vec!["library", "bibliothek", "sqlite"],
            command: PaletteCommand::OpenLibraryFile,
            checked: false,
        },
    ];
    if active_workspace.is_some_and(WorkspaceId::has_search) {
        action_entries.push(PaletteEntry {
            label: I18n::t(locale, "app", "menu.find").to_owned(),
            keywords: vec!["find", "search", "suchen", "filter"],
            command: PaletteCommand::FocusSearch,
            checked: false,
        });
    }

    let appearance_entries = vec![
        PaletteEntry {
            label: I18n::t(locale, "ui-appearance", "graphite").to_owned(),
            keywords: vec!["theme", "palette", "graphite", "graphit"],
            command: PaletteCommand::SetPalette(NeonPaletteId::Graphite),
            checked: current_palette == NeonPaletteId::Graphite,
        },
        PaletteEntry {
            label: I18n::t(locale, "ui-appearance", "club").to_owned(),
            keywords: vec!["theme", "palette", "club"],
            command: PaletteCommand::SetPalette(NeonPaletteId::Club),
            checked: current_palette == NeonPaletteId::Club,
        },
        PaletteEntry {
            label: I18n::t(locale, "ui-appearance", "paper").to_owned(),
            keywords: vec!["theme", "palette", "paper", "papier"],
            command: PaletteCommand::SetPalette(NeonPaletteId::Paper),
            checked: current_palette == NeonPaletteId::Paper,
        },
        PaletteEntry {
            label: I18n::t(locale, "ui-appearance", "ocean").to_owned(),
            keywords: vec!["theme", "palette", "ocean", "blue", "blau"],
            command: PaletteCommand::SetPalette(NeonPaletteId::Ocean),
            checked: current_palette == NeonPaletteId::Ocean,
        },
        PaletteEntry {
            label: I18n::t(locale, "ui-appearance", "leonie").to_owned(),
            keywords: vec!["theme", "palette", "leonie", "pink", "rosa"],
            command: PaletteCommand::SetPalette(NeonPaletteId::Leonie),
            checked: current_palette == NeonPaletteId::Leonie,
        },
        PaletteEntry {
            label: I18n::t(locale, "ui-appearance", "light").to_owned(),
            keywords: vec!["mode", "light", "hell", "appearance"],
            command: PaletteCommand::SetMode(ThemeMode::Light),
            checked: current_mode == ThemeMode::Light,
        },
        PaletteEntry {
            label: I18n::t(locale, "ui-appearance", "dark").to_owned(),
            keywords: vec!["mode", "dark", "dunkel", "appearance"],
            command: PaletteCommand::SetMode(ThemeMode::Dark),
            checked: current_mode == ThemeMode::Dark,
        },
        PaletteEntry {
            label: I18n::t(locale, "ui-appearance", "system").to_owned(),
            keywords: vec!["mode", "system", "auto", "appearance"],
            command: PaletteCommand::SetMode(ThemeMode::System),
            checked: current_mode == ThemeMode::System,
        },
    ];

    let mut sections = vec![
        PaletteSection {
            heading: I18n::t(locale, "app", "menu.view").to_owned(),
            entries: nav_entries,
        },
        PaletteSection {
            heading: I18n::t(locale, "app", "menu.file").to_owned(),
            entries: action_entries,
        },
        PaletteSection {
            heading: I18n::t(locale, "ui-appearance", "appearance").to_owned(),
            entries: appearance_entries,
        },
        PaletteSection {
            heading: I18n::t(locale, "workspace", "positions").to_owned(),
            entries: {
                let mut entries = vec![
                    PaletteEntry {
                        label: I18n::t(locale, "position-browser", "paletteTabSaved").to_owned(),
                        keywords: vec![
                            "positions",
                            "positionen",
                            "saved",
                            "gespeichert",
                            "bookmarks",
                        ],
                        command: PaletteCommand::PositionsSubView(PositionsSubView::SavedPositions),
                        checked: false,
                    },
                    PaletteEntry {
                        label: I18n::t(locale, "position-browser", "paletteTabDecisions")
                            .to_owned(),
                        keywords: vec![
                            "positions",
                            "positionen",
                            "decisions",
                            "entscheidungen",
                            "blunders",
                            "errors",
                        ],
                        command: PaletteCommand::PositionsSubView(PositionsSubView::DecisionSearch),
                        checked: false,
                    },
                    PaletteEntry {
                        label: I18n::t(locale, "position-browser", "paletteTabSimilar").to_owned(),
                        keywords: vec![
                            "positions",
                            "positionen",
                            "similar",
                            "aehnlich",
                            "practice",
                        ],
                        command: PaletteCommand::PositionsSubView(
                            PositionsSubView::SimilarPositions,
                        ),
                        checked: false,
                    },
                    PaletteEntry {
                        label: I18n::t(locale, "position-browser", "paletteNewPosition").to_owned(),
                        keywords: vec!["positions", "positionen", "new", "editor", "xgid", "gnubg"],
                        command: PaletteCommand::PositionsNewPosition,
                        checked: false,
                    },
                ];
                if active_workspace == Some(WorkspaceId::Positions) {
                    entries.push(PaletteEntry {
                        label: I18n::t(locale, "position-browser", "paletteRefresh").to_owned(),
                        keywords: vec![
                            "positions",
                            "positionen",
                            "refresh",
                            "aktualisieren",
                            "reload",
                        ],
                        command: PaletteCommand::PositionsRefresh,
                        checked: false,
                    });
                }
                entries
            },
        },
        PaletteSection {
            heading: I18n::t(locale, "workspace", "database").to_owned(),
            entries: if active_workspace == Some(WorkspaceId::Library) {
                vec![
                    PaletteEntry {
                        label: I18n::t(locale, "library", "toggleInspector").to_owned(),
                        keywords: vec![
                            "library",
                            "database",
                            "inspector",
                            "details",
                            "preview",
                            "match",
                        ],
                        command: PaletteCommand::LibraryToggleInspector,
                        checked: false,
                    },
                    PaletteEntry {
                        label: I18n::t(locale, "library", "refresh").to_owned(),
                        keywords: vec!["library", "database", "refresh", "aktualisieren", "reload"],
                        command: PaletteCommand::LibraryRefresh,
                        checked: false,
                    },
                ]
            } else {
                Vec::new()
            },
        },
        PaletteSection {
            heading: I18n::t(locale, "workspace", "players").to_owned(),
            entries: {
                let mut entries = vec![
                    PaletteEntry {
                        label: I18n::t(locale, "player-directory", "paletteTabProfile").to_owned(),
                        keywords: vec!["players", "spieler", "profile", "profil", "pr"],
                        command: PaletteCommand::PlayersTab(PlayersTab::Profile),
                        checked: false,
                    },
                    PaletteEntry {
                        label: I18n::t(locale, "player-directory", "paletteTabStats").to_owned(),
                        keywords: vec![
                            "players",
                            "spieler",
                            "stats",
                            "statistik",
                            "luck",
                            "dice",
                            "rivals",
                        ],
                        command: PaletteCommand::PlayersTab(PlayersTab::Stats),
                        checked: false,
                    },
                    PaletteEntry {
                        label: I18n::t(locale, "player-directory", "paletteTabInsights").to_owned(),
                        keywords: vec![
                            "players",
                            "spieler",
                            "insights",
                            "einblicke",
                            "radar",
                            "themes",
                            "coach",
                        ],
                        command: PaletteCommand::PlayersTab(PlayersTab::Insights),
                        checked: false,
                    },
                ];
                if active_workspace == Some(WorkspaceId::Players) {
                    entries.extend([
                        PaletteEntry {
                            label: I18n::t(locale, "player-directory", "paletteBack").to_owned(),
                            keywords: vec!["players", "spieler", "back", "zurueck", "history"],
                            command: PaletteCommand::PlayersNavigateBack,
                            checked: false,
                        },
                        PaletteEntry {
                            label: I18n::t(locale, "player-directory", "paletteForward").to_owned(),
                            keywords: vec!["players", "spieler", "forward", "vorwaerts", "history"],
                            command: PaletteCommand::PlayersNavigateForward,
                            checked: false,
                        },
                        PaletteEntry {
                            label: I18n::t(locale, "player-directory", "paletteRefresh").to_owned(),
                            keywords: vec![
                                "players",
                                "spieler",
                                "refresh",
                                "aktualisieren",
                                "reload",
                            ],
                            command: PaletteCommand::PlayersRefresh,
                            checked: false,
                        },
                    ]);
                }
                entries
            },
        },
    ];

    if has_open_match {
        sections.push(PaletteSection {
            heading: I18n::t(locale, "workspace", "analysis").to_owned(),
            entries: vec![
                PaletteEntry {
                    label: I18n::t(locale, "app", "gameAnalysis.start").to_owned(),
                    keywords: vec!["analyze", "game", "spiel", "analyse"],
                    command: PaletteCommand::AnalyzeGame,
                    checked: false,
                },
                PaletteEntry {
                    label: I18n::t(locale, "app", "gameAnalysis.scopeMatch").to_owned(),
                    keywords: vec!["analyze", "match", "analyse"],
                    command: PaletteCommand::AnalyzeMatch,
                    checked: false,
                },
                PaletteEntry {
                    label: I18n::t(locale, "app", "app.previousMove").to_owned(),
                    keywords: vec!["previous", "move", "prev", "zurueck"],
                    command: PaletteCommand::PrevPosition,
                    checked: false,
                },
                PaletteEntry {
                    label: I18n::t(locale, "app", "app.nextMove").to_owned(),
                    keywords: vec!["next", "move", "vor"],
                    command: PaletteCommand::NextPosition,
                    checked: false,
                },
                PaletteEntry {
                    label: I18n::t(locale, "board-review", "previousError").to_owned(),
                    keywords: vec!["previous", "error", "blunder", "fehler"],
                    command: PaletteCommand::PrevError,
                    checked: false,
                },
                PaletteEntry {
                    label: I18n::t(locale, "workspace", "nextError").to_owned(),
                    keywords: vec!["next", "error", "blunder", "fehler"],
                    command: PaletteCommand::NextError,
                    checked: false,
                },
                PaletteEntry {
                    label: I18n::t(locale, "app", "analysis.diceEquity").to_owned(),
                    keywords: vec!["dice", "equity", "distribution", "wuerfel"],
                    command: PaletteCommand::ToggleDiceEquity,
                    checked: false,
                },
                PaletteEntry {
                    label: I18n::t(locale, "rollouts", "checker").to_owned(),
                    keywords: vec!["rollout", "checker", "move", "neongammon", "zuege"],
                    command: PaletteCommand::RolloutChecker,
                    checked: false,
                },
                PaletteEntry {
                    label: I18n::t(locale, "rollouts", "cube").to_owned(),
                    keywords: vec!["rollout", "cube", "double", "neongammon", "doppler"],
                    command: PaletteCommand::RolloutCube,
                    checked: false,
                },
                PaletteEntry {
                    label: I18n::t(locale, "app", "app.positionId").to_owned(),
                    keywords: vec!["copy", "position", "id", "gnubg"],
                    command: PaletteCommand::CopyPositionId,
                    checked: false,
                },
            ],
        });
    }

    sections
}

/// Interactive view embedded inside the `⌘K` Command Palette modal dialog.
pub struct CommandPaletteView {
    shell: Entity<AppShell>,
    state: Entity<CommandState>,
    has_open_match: bool,
    active_workspace: Option<WorkspaceId>,
}

impl CommandPaletteView {
    pub fn new(
        shell: Entity<AppShell>,
        active_workspace: Option<WorkspaceId>,
        has_open_match: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        state.update(cx, |s, cx| s.focus(window, cx));
        Self {
            shell,
            state,
            has_open_match,
            active_workspace,
        }
    }

    /// Exposes the underlying [`CommandState`] for headless tests.
    #[cfg(test)]
    pub fn command_state(&self) -> &Entity<CommandState> {
        &self.state
    }
}

impl Render for CommandPaletteView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let (palette_id, mode) = cx
            .try_global::<NeonTheme>()
            .map(|t| (t.palette_id, t.mode))
            .unwrap_or_default();

        let mut sections = build_palette_sections(
            locale,
            self.active_workspace,
            palette_id,
            mode,
            self.has_open_match,
        );

        if !self.shell.read(cx).can_rollout_cube(cx) {
            for section in &mut sections {
                section
                    .entries
                    .retain(|entry| entry.command != PaletteCommand::RolloutCube);
            }
        }
        let command_lookup: Vec<Vec<PaletteCommand>> = sections
            .iter()
            .map(|section| section.entries.iter().map(|entry| entry.command).collect())
            .collect();

        let shell_for_confirm = self.shell.clone();
        let mut command = Command::new(&self.state)
            .bordered(false)
            .max_h(px(380.0))
            .placeholder(I18n::t(locale, "app", "commandPalette.placeholder"))
            .empty(move |_, _, cx| {
                let loc = current_locale(cx);
                let pal = NeonTheme::current_palette(cx);
                div()
                    .py(px(24.0))
                    .text_body()
                    .text_color(pal.muted)
                    .child(I18n::t(loc, "app", "commandPalette.empty"))
            })
            .on_confirm(move |index: IndexPath, window, cx| {
                let Some(cmd) = command_lookup
                    .get(index.section)
                    .and_then(|rows| rows.get(index.row))
                    .copied()
                else {
                    return;
                };
                window.close_dialog(cx);
                shell_for_confirm.update(cx, |shell, cx| {
                    shell.execute_palette_command(cmd, window, cx);
                });
            });

        for section in sections {
            let mut group = CommandGroup::new().label(section.heading);
            for entry in section.entries {
                group = group.item(
                    CommandItem::new()
                        .label(entry.label)
                        .keywords(entry.keywords)
                        .checked(entry.checked),
                );
            }
            command = command.group(group);
        }

        div()
            .id("command-palette-modal")
            .test_support()
            .v_flex()
            .w_full()
            .bg(p.surface)
            .child(command)
    }
}

/// Opens the `⌘K` Command Palette modal dialog and returns its view entity.
pub(crate) fn open_command_palette_dialog(
    shell: Entity<AppShell>,
    active_workspace: Option<WorkspaceId>,
    has_open_match: bool,
    window: &mut Window,
    cx: &mut App,
) -> Entity<CommandPaletteView> {
    let shell_on_close = shell.clone();
    let view =
        cx.new(|cx| CommandPaletteView::new(shell, active_workspace, has_open_match, window, cx));
    let body = view.clone();
    let config =
        ModalConfig::new(UiText::localized("app", "menu.commandPalette")).size(ModalSize::Standard);
    open_modal_dialog(
        window,
        cx,
        config,
        move |_, _| body.clone().into_any_element(),
        None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        Some(std::rc::Rc::new(move |_, _, cx| {
            shell_on_close.update(cx, |shell, _| {
                shell.clear_active_command_palette();
            });
        })),
    );
    view
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_pane_widths_follows_the_active_workspace() {
        for (workspace, expected) in [
            (Some(WorkspaceId::Study), true),
            (Some(WorkspaceId::Analysis), true),
            (Some(WorkspaceId::Positions), true),
            (Some(WorkspaceId::Library), true),
            (Some(WorkspaceId::Extras), false),
            (None, false),
        ] {
            for has_open_match in [false, true] {
                let sections = build_palette_sections(
                    Locale::En,
                    workspace,
                    NeonPaletteId::Graphite,
                    ThemeMode::System,
                    has_open_match,
                );
                let offered = sections
                    .iter()
                    .flat_map(|section| &section.entries)
                    .any(|entry| matches!(entry.command, PaletteCommand::ResetPaneWidths));
                assert_eq!(
                    offered, expected,
                    "{workspace:?}, has_open_match = {has_open_match}"
                );
            }
        }
    }

    #[test]
    fn find_is_offered_only_in_workspaces_with_a_search() {
        let views = std::iter::once(None).chain(WorkspaceId::ALL.iter().copied().map(Some));
        for workspace in views {
            let sections = build_palette_sections(
                Locale::En,
                workspace,
                NeonPaletteId::Graphite,
                ThemeMode::System,
                true,
            );
            let offered = sections
                .iter()
                .flat_map(|section| &section.entries)
                .any(|entry| matches!(entry.command, PaletteCommand::FocusSearch));
            assert_eq!(
                offered,
                workspace.is_some_and(WorkspaceId::has_search),
                "{workspace:?}"
            );
        }
    }

    #[test]
    fn players_tabs_are_exposed_and_players_nav_commands_follow_active_workspace() {
        for locale in [Locale::En, Locale::De] {
            let off = build_palette_sections(
                locale,
                Some(WorkspaceId::Library),
                NeonPaletteId::Graphite,
                ThemeMode::System,
                false,
            );
            let off_cmds: Vec<PaletteCommand> = off
                .iter()
                .flat_map(|s| s.entries.iter().map(|e| e.command))
                .collect();
            assert!(off_cmds.contains(&PaletteCommand::PlayersTab(PlayersTab::Profile)));
            assert!(off_cmds.contains(&PaletteCommand::PlayersTab(PlayersTab::Stats)));
            assert!(off_cmds.contains(&PaletteCommand::PlayersTab(PlayersTab::Insights)));
            assert!(!off_cmds.contains(&PaletteCommand::PlayersNavigateBack));
            assert!(!off_cmds.contains(&PaletteCommand::PlayersNavigateForward));
            assert!(!off_cmds.contains(&PaletteCommand::PlayersRefresh));

            let on = build_palette_sections(
                locale,
                Some(WorkspaceId::Players),
                NeonPaletteId::Graphite,
                ThemeMode::System,
                false,
            );
            let on_cmds: Vec<PaletteCommand> = on
                .iter()
                .flat_map(|s| s.entries.iter().map(|e| e.command))
                .collect();
            assert!(on_cmds.contains(&PaletteCommand::PlayersNavigateBack));
            assert!(on_cmds.contains(&PaletteCommand::PlayersNavigateForward));
            assert!(on_cmds.contains(&PaletteCommand::PlayersRefresh));
        }
    }
}
