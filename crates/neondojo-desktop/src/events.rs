//! Cross-workspace typed event bus for desktop workspaces and dialogs.

use crate::settings::draft_guard::SettingsCategory;
use crate::shell::AppNotice;
use crate::workspaces::players::summary::PlayerSelection;
use gpui_kit::SharedString;
use neondojo::checker_themes::{CheckerTheme, CoachNote};
use neondojo::facade::BackendFacade;
use neondojo::game_plan::GamePlan;
use neondojo::player_directory::{PlayerQuery, PlayerSort};
use neondojo::recurring_mistakes::{DecisionKind, MistakeKind};
use uuid::Uuid;

/// Detail sub-tabs inside the Players workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlayersTab {
    Profile,
    Stats,
    Insights,
}

/// Filter preset routed from Players/Insights into Positions → All Analyzed Decisions.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DecisionSearchPreset {
    pub report: Option<neondojo::player_insights::PlayerStatsQuery>,
    pub cube_stage: Option<neondojo::recurring_mistakes::CubeStage>,
    /// Player display name or virtual profile name (`DecisionSearchQuery::player`).
    pub player_name: Option<String>,
    pub database_id: Option<Uuid>,
    pub kind: Option<DecisionKind>,
    pub mistake_kind: Option<MistakeKind>,
    pub game_plan: Option<GamePlan>,
    pub checker_theme: Option<CheckerTheme>,
    pub coach_note: Option<CoachNote>,
    /// Cube error category (`MissedDouble`, `PrematureDouble`, `WrongTake`, `WrongPass`).
    pub cube_error: Option<MistakeKind>,
    pub independent_only: Option<bool>,
    pub period: Option<String>,
    pub min_loss: Option<f64>,
    pub score_situation: Option<neondojo::player_insights::ScoreSituation>,
}

/// Resolves a displayed player name or alias to a [`PlayerSelection`] using the
/// backend facade. Returns `None` for uncatalogued names (such as engine bots).
pub async fn resolve_player_selection_by_name(
    facade: &BackendFacade,
    name: &str,
    prefer_virtual: bool,
) -> Option<PlayerSelection> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let needle = trimmed.to_lowercase();

    let lookup_virtual = async || -> Option<PlayerSelection> {
        let list = facade.list_virtual_profiles().await.ok()?;
        list.items
            .iter()
            .find(|vp| vp.name.trim().to_lowercase() == needle)
            .map(|vp| PlayerSelection::Virtual(vp.id))
    };

    let lookup_real = async || -> Option<PlayerSelection> {
        let page = facade
            .list_players(PlayerQuery {
                q: Some(trimmed.to_owned()),
                after: None,
                sort: PlayerSort::Matches,
                direction: None,
                exclude_id: None,
                page: Some(1),
                limit: Some(25),
            })
            .await
            .ok()?;
        if let Some(hit) = page.items.iter().find(|hit| {
            hit.profile.display_name.trim().to_lowercase() == needle
                || hit
                    .matching_alias
                    .as_ref()
                    .is_some_and(|alias| alias.name.trim().to_lowercase() == needle)
        }) {
            return Some(PlayerSelection::Real(hit.profile.id));
        }
        (page.items.len() == 1).then(|| PlayerSelection::Real(page.items[0].profile.id))
    };

    if prefer_virtual {
        if let Some(sel) = lookup_virtual().await {
            return Some(sel);
        }
        lookup_real().await
    } else {
        if let Some(sel) = lookup_real().await {
            return Some(sel);
        }
        lookup_virtual().await
    }
}

/// Resolves a displayed player name or alias via the active backend facade and emits
/// [`WorkspaceEvent::OpenPlayer`] on `cx` when a matching real or virtual profile exists.
pub fn open_player_by_name<T: gpui_kit::EventEmitter<WorkspaceEvent> + 'static>(
    name: String,
    tab: Option<PlayersTab>,
    prefer_virtual: bool,
    cx: &mut gpui_kit::Context<T>,
) {
    let Some(facade) = cx
        .try_global::<crate::app_context::DesktopAppContext>()
        .and_then(|ctx| ctx.facade())
    else {
        return;
    };
    if cx
        .try_global::<crate::tokio_bridge::TokioBridge>()
        .is_none()
    {
        return;
    }
    let read = crate::tokio_bridge::TokioBridge::read(cx, move || async move {
        resolve_player_selection_by_name(&facade, &name, prefer_virtual).await
    });
    cx.spawn(async move |this, cx| {
        if let Ok(Some(selection)) = read.await {
            let _ = this.update(cx, |_, cx| {
                cx.emit(WorkspaceEvent::OpenPlayer { selection, tab });
            });
        }
    })
    .detach();
}

/// Existing matches a library change may have deleted or edited, so views that
/// show one of them can load it again or close it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ChangedMatches {
    /// Only new matches were added, for example by an import.
    #[default]
    None,
    /// These matches were deleted, moved, tagged or edited.
    Some(Vec<Uuid>),
    /// An unknown set, for example after a database was emptied or deleted.
    Any,
}

impl ChangedMatches {
    pub fn includes(&self, match_id: Uuid) -> bool {
        match self {
            Self::None => false,
            Self::Some(ids) => ids.contains(&match_id),
            Self::Any => true,
        }
    }
}

/// Events emitted by workspaces (`EventEmitter<WorkspaceEvent>`) and routed by [`crate::shell::AppShell`].
#[derive(Debug, Clone)]
pub enum WorkspaceEvent {
    /// The visible Analysis match changed or finished loading. Refresh native menu availability.
    AnalysisMatchChanged,
    GnubgAvailability(bool),
    /// Import a Finder selection through the shared Library import workflow.
    ImportMatchFiles(crate::ui::drop_zone::DroppedMatchBatch),
    /// Open a match (and optional game/position/cube decision) in the Analysis workspace.
    OpenMatchInAnalysis {
        match_id: Uuid,
        game_no: Option<i32>,
        position_id: Option<Uuid>,
        decision_no: Option<i32>,
    },
    /// Open a recorded move and its note by their stable occurrence in the match.
    OpenRecordedMoveInAnalysis {
        match_id: Uuid,
        game_no: i32,
        move_id: Uuid,
    },
    /// Open or resume a live/paused play session in the Play workspace.
    OpenPlaySession {
        session_id: Uuid,
        resume: bool,
    },
    /// Open the specified database in the Match Library.
    OpenLibraryDatabase {
        database_id: Uuid,
    },
    /// Jump to Match Library with an exact GNUbg Position ID filter applied.
    SearchPositionInLibrary {
        position_id: String,
    },
    /// Start bulk match analysis in Match Library for the given match IDs.
    StartBulkAnalysis {
        match_ids: Vec<Uuid>,
    },
    /// Open a specific Extras sub-tool (`benchmark`, `matches`, `backup`, `versions`).
    OpenExtrasTool {
        tool: SharedString,
    },
    /// Open the Settings modal on a specific category.
    OpenSettings {
        category: SettingsCategory,
    },
    /// Open Study reports for a specific match.
    OpenStudyReport {
        match_id: Uuid,
    },
    /// Open a real or virtual player profile in the Players workspace, optionally selecting a detail tab.
    OpenPlayer {
        selection: PlayerSelection,
        tab: Option<PlayersTab>,
    },
    /// Open Positions → All Analyzed Decisions with a pre-filled filter preset.
    SearchDecisions(DecisionSearchPreset),
    /// Notify listeners that library matches/databases changed.
    LibraryMutated {
        changed: ChangedMatches,
    },
    /// Notify listeners that an analysis job started, progressed, completed, or failed.
    AnalysisJobChanged {
        match_id: Option<Uuid>,
        active_jobs: usize,
    },
    /// Notify Analysis to invalidate cached data after Play switches to Competition mode.
    PlaySwitchedToCompetition {
        match_id: Uuid,
    },
    /// Notify listeners that annotations were saved for a match.
    AnnotationSaved {
        match_id: Uuid,
    },
    /// Notify listeners that My player profile was set in the player database.
    MyPlayerProfileChanged,
    /// Request a full desktop entity reset (for example after restoring a database backup).
    TriggerAppReset {
        reason: SharedString,
    },
    /// Surface a banner notice in [`crate::shell::AppShell`]'s `AppNotices` strip.
    ShowNotice(AppNotice),
    /// Toggle the global benchmark-busy banner below the header.
    SetBenchmarkBusy(bool),
}
