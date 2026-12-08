//! Cross-workspace typed event bus for desktop workspaces and dialogs.

use crate::settings::draft_guard::SettingsCategory;
use crate::shell::AppNotice;
use gpui_kit::SharedString;
use uuid::Uuid;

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
    OpenPlaySession { session_id: Uuid, resume: bool },
    /// Open the specified database in the Match Library.
    OpenLibraryDatabase { database_id: Uuid },
    /// Jump to Match Library with an exact GNUbg Position ID filter applied.
    SearchPositionInLibrary { position_id: String },
    /// Start bulk match analysis in Match Library for the given match IDs.
    StartBulkAnalysis { match_ids: Vec<Uuid> },
    /// Open a specific Extras sub-tool (`benchmark`, `matches`, `backup`, `versions`).
    OpenExtrasTool { tool: SharedString },
    /// Open the Settings modal on a specific category.
    OpenSettings { category: SettingsCategory },
    /// Open Study reports for a specific match.
    OpenStudyReport { match_id: Uuid },
    /// Notify listeners that library matches/databases changed.
    LibraryMutated { changed: ChangedMatches },
    /// Notify listeners that an analysis job started, progressed, completed, or failed.
    AnalysisJobChanged {
        match_id: Option<Uuid>,
        active_jobs: usize,
    },
    /// Notify Analysis to invalidate cached data after Play switches to Competition mode.
    PlaySwitchedToCompetition { match_id: Uuid },
    /// Notify listeners that annotations were saved for a match.
    AnnotationSaved { match_id: Uuid },
    /// Request a full desktop entity reset (for example after restoring a database backup).
    TriggerAppReset { reason: SharedString },
    /// Surface a banner notice in [`crate::shell::AppShell`]'s `AppNotices` strip.
    ShowNotice(AppNotice),
    /// Toggle the global benchmark-busy banner below the header.
    SetBenchmarkBusy(bool),
}
