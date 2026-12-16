//! Versioned local desktop UI state.
//!
//! Persisted atomically (write temp file → rename) to
//! `~/Library/Application Support/NeonDojo/ui-state.json` on macOS.

use crate::theme::{NeonPaletteId, ThemeMode};
use gpui_kit::{App, Global};
use neondojo_board::audio::SoundPair;
use neondojo_rules::options::analysis_board_width_bounds;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, mpsc};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub const UI_STATE_SCHEMA_VERSION: u32 = 1;
pub const MAX_SAVED_BOARD_THEME_NAME_LEN: usize = 80;
const DEFAULT_LOCALE: &str = "en";
const DEFAULT_BOARD_THEME: &str = "forest";
const DEFAULT_EXTRAS_TOOL: &str = "benchmark";
const ALL_CARDS_DECK: &str = "__all__";
pub(crate) const MAX_COLUMN_WIDTH: u32 = 2400;
const DEBOUNCE_WINDOW: Duration = Duration::from_millis(150);

/// Persisted top-level desktop window frame in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowBoundsPref {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub maximized: bool,
}

impl WindowBoundsPref {
    pub fn sanitized(self) -> Option<Self> {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
        {
            return None;
        }
        Some(Self {
            x: self.x.clamp(-16_384.0, 16_384.0),
            y: self.y.clamp(-16_384.0, 16_384.0),
            width: self.width.clamp(800.0, 7_680.0),
            height: self.height.clamp(600.0, 4_320.0),
            maximized: self.maximized,
        })
    }
}

/// Cached appearance preference for immediate first-frame startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedAppearance {
    #[serde(default)]
    pub theme: NeonPaletteId,
    #[serde(default)]
    pub mode: ThemeMode,
}

impl Default for CachedAppearance {
    fn default() -> Self {
        Self {
            theme: NeonPaletteId::Graphite,
            mode: ThemeMode::System,
        }
    }
}

/// Last opened match/game/position in Analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSelection {
    pub match_id: Uuid,
    pub game_no: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_id: Option<Uuid>,
    /// Displayed move number. Older state files only carry the exact position ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ply: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_no: Option<i32>,
}

/// Independent Analysis board pane widths per sub-tab (`320..=1680` px).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisBoardWidths {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub errors: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub statistics: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<u32>,
}

impl AnalysisBoardWidths {
    pub fn clamp_all(&mut self) {
        let (min_w, max_w) = analysis_board_width_bounds();
        let min_w = min_w.max(0) as u32;
        let max_w = max_w.max(min_w as i32) as u32;
        for w in [
            &mut self.default_width,
            &mut self.overview,
            &mut self.errors,
            &mut self.statistics,
            &mut self.notes,
        ]
        .into_iter()
        .flatten()
        {
            *w = (*w).clamp(min_w, max_w);
        }
    }
}

/// Local Match Library table & bulk-analysis session preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryLayout {
    pub visible_columns: Vec<String>,
    pub column_order: Vec<String>,
    pub column_widths: BTreeMap<String, u32>,
    pub sort: TableSort,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryUiPrefs {
    #[serde(default)]
    pub layout: String,
    #[serde(default)]
    pub layouts: BTreeMap<String, LibraryLayout>,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default)]
    pub emphasize_pr: u8,
    #[serde(default)]
    pub luck_bars: bool,
    #[serde(default)]
    pub database_id: String,
    #[serde(default)]
    pub visible_columns: Vec<String>,
    #[serde(default)]
    pub column_order: Vec<String>,
    #[serde(default)]
    pub column_widths: BTreeMap<String, u32>,
    /// Map of tracked bulk-analysis job IDs to their database UUID (or `None` for all).
    #[serde(default)]
    pub bulk_analysis_jobs: BTreeMap<Uuid, Option<Uuid>>,
    /// Persisted sidebar width in logical pixels (`200..=360`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<u32>,
    /// Whether the right-hand Match Quick Inspector pane is open.
    #[serde(default)]
    pub inspector_open: bool,
    /// Persisted Match Quick Inspector width in logical pixels (`240..=480`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspector_width: Option<u32>,
}

/// Local Saved Positions / Decisions table and workspace preferences.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PositionsUiPrefs {
    #[serde(default)]
    pub visible_columns: Vec<String>,
    #[serde(default)]
    pub column_widths: BTreeMap<String, u32>,
    #[serde(default)]
    pub show_played: bool,
    /// Active Positions sub-view (`"saved"`, `"decisions"`, or `"similar"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_sub_view: Option<String>,
    /// Persisted visible column IDs for the All Analyzed Decisions table.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decision_visible_columns: Vec<String>,
    /// Shared preview pane width in logical pixels across Saved, Decisions, and Similar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_width: Option<u32>,
}

/// The library that owns a queued round.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PracticeStore {
    Library(PathBuf),
    /// Preserve unrecognized origins on save without replaying them into a library.
    #[serde(untagged)]
    Unrecognized(serde_json::Value),
}

impl PracticeStore {
    pub fn configured(bootstrap: &crate::app_context::ResolvedBootstrap) -> Option<Self> {
        if let Some(path) = &bootstrap.library {
            return Some(Self::Library(
                path.canonicalize().unwrap_or_else(|_| path.clone()),
            ));
        }
        None
    }
}

/// Pending similar-practice result queued for retry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingSimilarPractice {
    /// Older UI-state files have no reliable evidence of the originating store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<PracticeStore>,
    pub id: Uuid,
    pub payload_json: String,
}

/// A per-profile training baseline. The period is relative on recall.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrainingView {
    pub query: neondojo::player_insights::PlayerStatsQuery,
    pub period: String,
    pub focus: neondojo::player_insights::InsightFocus,
    pub reference: Option<neondojo::player_insights::InsightPlayer>,
    pub saved_at: i64,
    pub contribution: f64,
    pub decisions: usize,
}

/// Local Players workspace preferences (detail sub-tab, filters, chart modes, sidebar width).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayersUiPrefs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xg_folder: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub training_views: Vec<TrainingView>,
    #[serde(default = "default_players_detail_tab")]
    pub detail_tab: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating_profile: Option<Uuid>,
    #[serde(default = "default_players_all")]
    pub period: String,
    #[serde(default)]
    pub independent_only: bool,
    #[serde(default = "default_players_all")]
    pub dice_phase: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database_id: Option<String>,
    #[serde(default = "default_players_all")]
    pub format_filter: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_n_matches: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<f32>,
    #[serde(default = "default_players_ranking_mode")]
    pub ranking_mode: String,
    #[serde(default = "default_true")]
    pub radar_capped: bool,
    #[serde(default = "default_players_luck_mode")]
    pub luck_mode: String,
}

impl Default for PlayersUiPrefs {
    fn default() -> Self {
        Self {
            xg_folder: None,
            training_views: vec![],
            detail_tab: default_players_detail_tab(),
            period: default_players_all(),
            rating_profile: None,
            independent_only: false,
            dice_phase: default_players_all(),
            database_id: None,
            format_filter: default_players_all(),
            last_n_matches: None,
            sidebar_width: None,
            ranking_mode: default_players_ranking_mode(),
            radar_capped: true,
            luck_mode: default_players_luck_mode(),
        }
    }
}

impl PlayersUiPrefs {
    pub fn sanitize(&mut self) {
        if !matches!(self.detail_tab.as_str(), "profile" | "stats" | "insights") {
            self.detail_tab = default_players_detail_tab();
        }
        if !matches!(self.period.as_str(), "all" | "year" | "quarter" | "month") {
            self.period = default_players_all();
        }
        if !matches!(
            self.dice_phase.as_str(),
            "all" | "opening" | "contact" | "race"
        ) {
            self.dice_phase = default_players_all();
        }
        self.database_id = self.database_id.take().and_then(|id| {
            let trimmed = id.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        });
        if !matches!(self.format_filter.as_str(), "all" | "match" | "money")
            && self
                .format_filter
                .strip_prefix("points-")
                .and_then(|v| v.parse::<u16>().ok())
                .is_none()
        {
            self.format_filter = default_players_all();
        }
        if self.last_n_matches == Some(0) {
            self.last_n_matches = None;
        }
        self.sidebar_width = self
            .sidebar_width
            .filter(|w| w.is_finite())
            .map(|w| w.clamp(180.0, 640.0));
        if !matches!(self.ranking_mode.as_str(), "absolute" | "impact" | "rate") {
            self.ranking_mode = default_players_ranking_mode();
        }
        if !matches!(
            self.luck_mode.as_str(),
            "per_match" | "per_game" | "cumulative" | "per_100_rolls"
        ) {
            self.luck_mode = default_players_luck_mode();
        }
    }
}

/// Local Study & Flashcard session preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyUiPrefs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accuracy_goal: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loss_goal_milli: Option<u16>,
    #[serde(default = "default_deck_id")]
    pub deck_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub practice_round_id: Option<String>,
    #[serde(default)]
    pub independent_only: bool,
    #[serde(default)]
    pub pending_similar_practice: Vec<PendingSimilarPractice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_tab: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_player: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mistakes_database_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mistakes_min_loss: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mistakes_game_plan: Option<String>,
}

impl Default for StudyUiPrefs {
    fn default() -> Self {
        Self {
            accuracy_goal: None,
            loss_goal_milli: None,
            deck_id: default_deck_id(),
            practice_round_id: None,
            independent_only: false,
            pending_similar_practice: Vec::new(),
            active_tab: None,
            selected_player: None,
            mistakes_database_id: None,
            mistakes_min_loss: None,
            mistakes_game_plan: None,
        }
    }
}

/// Preferences for native tables, keyed by stable table identity.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TablePreferences {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub widths: BTreeMap<String, u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<TableSort>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_size: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableSort {
    pub column: String,
    pub descending: bool,
}

impl TableSort {
    pub fn new(column: impl Into<String>, descending: bool) -> Self {
        Self {
            column: column.into(),
            descending,
        }
    }
}

/// User-saved combination of board surface, checker set, doubling cube, and dice artwork.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedBoardTheme {
    pub id: Uuid,
    pub name: String,
    pub board_theme: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checker_theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cube_theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dice_theme: Option<String>,
}

impl SavedBoardTheme {
    /// Returns a normalized case-folded key for uniqueness and alphabetical sorting.
    pub fn name_key(name: &str) -> String {
        name.trim().to_lowercase()
    }

    /// Validates a user-entered saved theme name (trimmed, 1..=80 Unicode scalar values).
    pub fn validate_name(name: &str) -> Option<String> {
        let trimmed = name.trim();
        let len = trimmed.chars().count();
        if len == 0 || len > MAX_SAVED_BOARD_THEME_NAME_LEN {
            return None;
        }
        Some(trimmed.to_string())
    }

    /// Returns true if this saved theme's four artwork slots match the given values.
    pub fn matches_slots(
        &self,
        board_theme: &str,
        checker_theme: Option<&str>,
        cube_theme: Option<&str>,
        dice_theme: Option<&str>,
    ) -> bool {
        self.board_theme == board_theme
            && self.checker_theme.as_deref() == checker_theme
            && self.cube_theme.as_deref() == cube_theme
            && self.dice_theme.as_deref() == dice_theme
    }

    fn sanitized(mut self) -> Option<Self> {
        self.name = Self::validate_name(&self.name)?;
        self.board_theme = self.board_theme.trim().to_string();
        if self.board_theme.is_empty() {
            return None;
        }
        let clean_opt = |slot: Option<String>| {
            slot.and_then(|s| {
                let t = s.trim();
                (!t.is_empty()).then(|| t.to_string())
            })
        };
        self.checker_theme = clean_opt(self.checker_theme);
        self.cube_theme = clean_opt(self.cube_theme);
        self.dice_theme = clean_opt(self.dice_theme);
        Some(self)
    }
}

/// Local player shortcuts store identities only. Names are resolved in the open library.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DirectoryPrefs {
    pub favorites: Vec<Uuid>,
    pub compact: bool,
    pub match_details: bool,
}

/// Authoritative local desktop UI state persisted in `ui-state.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocalUiState {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub appearance: CachedAppearance,
    #[serde(default = "default_locale")]
    pub locale: String,
    #[serde(default = "default_board_theme")]
    pub board_theme: String,
    #[serde(default = "default_move_preview_arrow_color")]
    pub move_preview_arrow_color: String,
    #[serde(default = "default_move_preview_arrow_opacity")]
    pub move_preview_arrow_opacity: i32,
    #[serde(default = "default_true")]
    pub play_sounds: bool,
    #[serde(default = "default_sound_pair")]
    pub play_sound_pair: String,
    #[serde(default)]
    pub play_options: crate::workspaces::play::PlayOptions,
    #[serde(default)]
    pub play_marks: HashSet<(Uuid, i32, usize)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_selection: Option<WorkspaceSelection>,
    #[serde(default)]
    pub analysis_board_widths: AnalysisBoardWidths,
    #[serde(default)]
    pub library: LibraryUiPrefs,
    #[serde(default)]
    pub positions: PositionsUiPrefs,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tables: BTreeMap<String, TablePreferences>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_preview_width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub study_board_width: Option<u32>,
    #[serde(default = "default_extras_tool")]
    pub extras_tool: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_session_id: Option<Uuid>,
    /// Playing shows its move history as a slim rail instead of the full list.
    #[serde(default)]
    pub play_history_collapsed: bool,
    #[serde(default)]
    pub study: StudyUiPrefs,
    #[serde(default)]
    pub players: PlayersUiPrefs,
    #[serde(default)]
    pub player_directory: DirectoryPrefs,
    /// Bounds use display-local coordinates. When zoomed they describe the restore frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_bounds: Option<WindowBoundsPref>,
    /// Applying new limits can leave a zoomed window off center or below its maximum.
    #[serde(
        default,
        deserialize_with = "window_field",
        skip_serializing_if = "Option::is_none"
    )]
    pub window_zoomed: Option<WindowBoundsPref>,
    #[serde(
        default,
        deserialize_with = "window_field",
        skip_serializing_if = "Option::is_none"
    )]
    pub window_display: Option<Uuid>,
    #[serde(default, deserialize_with = "window_field")]
    pub window_size: crate::window_size::WindowSizePref,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saved_board_themes: Vec<SavedBoardTheme>,
}

impl Global for LocalUiState {}

// A damaged monitor ID or sizing preference should not discard unrelated local settings.
fn window_field<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

impl Default for LocalUiState {
    fn default() -> Self {
        Self {
            schema_version: UI_STATE_SCHEMA_VERSION,
            appearance: CachedAppearance::default(),
            locale: default_locale(),
            board_theme: default_board_theme(),
            move_preview_arrow_color: default_move_preview_arrow_color(),
            move_preview_arrow_opacity: default_move_preview_arrow_opacity(),
            play_sounds: true,
            play_sound_pair: default_sound_pair(),
            play_options: Default::default(),
            play_marks: Default::default(),
            workspace_selection: None,
            analysis_board_widths: AnalysisBoardWidths::default(),
            library: LibraryUiPrefs::default(),
            positions: PositionsUiPrefs::default(),
            tables: BTreeMap::new(),
            card_preview_width: None,
            study_board_width: None,
            extras_tool: default_extras_tool(),
            play_session_id: None,
            play_history_collapsed: false,
            study: StudyUiPrefs::default(),
            players: PlayersUiPrefs::default(),
            player_directory: DirectoryPrefs::default(),
            window_bounds: None,
            window_zoomed: None,
            window_display: None,
            window_size: Default::default(),
            saved_board_themes: Vec::new(),
        }
    }
}

impl LocalUiState {
    pub(crate) fn sound_pair(cx: &App) -> &'static SoundPair {
        cx.try_global::<Self>()
            .map(|state| SoundPair::by_id(&state.play_sound_pair))
            .unwrap_or(&SoundPair::ORIGINAL)
    }

    /// Returns the NeonDojo application-support directory.
    ///
    /// On macOS this resolves to `~/Library/Application Support/NeonDojo`.
    #[cfg(not(test))]
    pub fn app_support_dir() -> PathBuf {
        let base = dirs::data_local_dir()
            .or_else(dirs::config_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("NeonDojo")
    }

    #[cfg(test)]
    pub fn app_support_dir() -> PathBuf {
        static DIRECTORY: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
        DIRECTORY
            .get_or_init(|| tempfile::tempdir().expect("create isolated desktop test settings"))
            .path()
            .join("NeonDojo")
    }

    /// Returns the default application-support path for `ui-state.json`.
    ///
    /// On macOS this resolves to `~/Library/Application Support/NeonDojo/ui-state.json`.
    pub fn default_path() -> PathBuf {
        Self::app_support_dir().join("ui-state.json")
    }

    /// Loads state from disk, falling back cleanly to defaults if missing or corrupt.
    pub fn load_or_default(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(mut state) = serde_json::from_str::<Self>(&raw) else {
            tracing::warn!(
                "corrupt local UI state at {}; using defaults",
                path.display()
            );
            return Self::default();
        };
        state.sanitize();
        state
    }

    /// Normalizes retired locales, invalid game numbers, and out-of-range widths.
    pub fn sanitize(&mut self) {
        self.schema_version = UI_STATE_SCHEMA_VERSION;
        self.locale = normalize_locale(&self.locale).to_string();
        if self.board_theme.trim().is_empty() {
            self.board_theme = default_board_theme();
        }
        if !neondojo_rules::options::valid_move_preview_arrow_color(&self.move_preview_arrow_color)
        {
            self.move_preview_arrow_color = default_move_preview_arrow_color();
        }
        let (min_opacity, max_opacity, _) =
            neondojo_rules::options::move_preview_arrow_opacity_bounds();
        self.move_preview_arrow_opacity = self
            .move_preview_arrow_opacity
            .clamp(min_opacity, max_opacity);
        if let Some(sel) = &self.workspace_selection
            && sel.game_no < 1
        {
            self.workspace_selection = None;
        }
        self.analysis_board_widths.clamp_all();
        for width in self.library.column_widths.values_mut() {
            *width = (*width).clamp(24, MAX_COLUMN_WIDTH);
        }
        if let Some(width) = &mut self.library.sidebar_width {
            *width = (*width).clamp(200, 360);
        }
        if let Some(width) = &mut self.library.inspector_width {
            *width = (*width).clamp(240, 480);
        }
        for width in self.positions.column_widths.values_mut() {
            *width = (*width).clamp(24, MAX_COLUMN_WIDTH);
        }
        if let Some(sub_view) = self.positions.active_sub_view.as_deref()
            && !matches!(sub_view, "saved" | "decisions" | "similar")
        {
            self.positions.active_sub_view = None;
        }
        if let Some(width) = &mut self.positions.preview_width {
            *width = (*width).clamp(300, 960);
        }
        for width in self
            .tables
            .values_mut()
            .flat_map(|table| table.widths.values_mut())
        {
            *width = (*width).clamp(24, MAX_COLUMN_WIDTH);
        }
        if let Some(width) = &mut self.card_preview_width {
            *width = (*width).clamp(240, 1680);
        }
        if let Some(width) = &mut self.study_board_width {
            *width = (*width).clamp(360, 1680);
        }
        self.extras_tool = crate::workspaces::extras::ExtrasTool::parse_lossy(&self.extras_tool)
            .as_str()
            .to_owned();
        self.play_sound_pair = SoundPair::by_id(&self.play_sound_pair).id.to_owned();
        if self.study.deck_id.trim().is_empty() {
            self.study.deck_id = default_deck_id();
        }
        self.players.sanitize();
        self.window_bounds = self.window_bounds.and_then(WindowBoundsPref::sanitized);
        self.window_zoomed = self
            .window_zoomed
            .and_then(WindowBoundsPref::sanitized)
            .filter(|_| self.window_bounds.is_some_and(|b| b.maximized));
        self.window_size.sanitize();
        let mut seen_ids = HashSet::new();
        let mut seen_names = HashSet::new();
        let mut sanitized_themes = Vec::with_capacity(self.saved_board_themes.len());
        for theme in self.saved_board_themes.drain(..) {
            if let Some(clean) = theme.sanitized() {
                let key = SavedBoardTheme::name_key(&clean.name);
                if seen_ids.insert(clean.id) && seen_names.insert(key) {
                    sanitized_themes.push(clean);
                }
            }
        }
        self.saved_board_themes = sanitized_themes;
    }

    /// Persists state atomically by writing a sibling temp file and renaming.
    pub fn save_atomic(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let mut sanitized = self.clone();
        sanitized.sanitize();
        let bytes = serde_json::to_vec_pretty(&sanitized)?;
        let tmp_name = format!(
            ".{}.{}.tmp",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("ui-state.json"),
            Uuid::new_v4()
        );
        let tmp_path = path.with_file_name(tmp_name);
        {
            let mut file = fs::File::create(&tmp_path)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        fs::rename(&tmp_path, path)?;
        Ok(())
    }

    /// Queues an off-thread debounced (~150 ms) atomic persistence write so
    /// interactive UI events (splitter release, selection stepping, window resize)
    /// never stall the GPUI main thread with synchronous `fsync`.
    pub fn save_debounced(&self, path: impl Into<PathBuf>) {
        DEBOUNCED_WRITER.schedule(path.into(), self.clone());
    }

    /// Flushes all pending debounced writes synchronously (e.g., on app shutdown).
    pub fn flush_pending_saves() {
        DEBOUNCED_WRITER.flush();
    }
}

enum WriterCommand {
    Save {
        path: PathBuf,
        state: Box<LocalUiState>,
    },
    Flush(mpsc::SyncSender<()>),
}

struct DebouncedStateWriter {
    tx: mpsc::Sender<WriterCommand>,
}

static DEBOUNCED_WRITER: LazyLock<DebouncedStateWriter> = LazyLock::new(DebouncedStateWriter::new);

impl DebouncedStateWriter {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel::<WriterCommand>();
        let _ = std::thread::Builder::new()
            .name("neondojo-ui-state-writer".to_string())
            .spawn(move || writer_loop(rx));
        Self { tx }
    }

    fn schedule(&self, path: PathBuf, state: LocalUiState) {
        let _ = self.tx.send(WriterCommand::Save {
            path,
            state: Box::new(state),
        });
    }

    fn flush(&self) {
        let (done_tx, done_rx) = mpsc::sync_channel(1);
        if self.tx.send(WriterCommand::Flush(done_tx)).is_ok() {
            let _ = done_rx.recv_timeout(Duration::from_secs(5));
        }
    }
}

fn writer_loop(rx: mpsc::Receiver<WriterCommand>) {
    let mut pending: HashMap<PathBuf, (LocalUiState, Instant)> = HashMap::new();

    loop {
        let next_deadline = pending.values().map(|(_, due)| *due).min();
        let recv_result = match next_deadline {
            Some(due) => {
                let wait = due.saturating_duration_since(Instant::now());
                rx.recv_timeout(wait)
            }
            None => rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };

        match recv_result {
            Ok(WriterCommand::Save { path, state }) => {
                pending.insert(path, (*state, Instant::now() + DEBOUNCE_WINDOW));
            }
            Ok(WriterCommand::Flush(ack)) => {
                for (path, (state, _)) in pending.drain() {
                    if let Err(err) = state.save_atomic(&path) {
                        tracing::warn!(
                            "failed to flush local UI state to {}: {err:#}",
                            path.display()
                        );
                    }
                }
                let _ = ack.send(());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let now = Instant::now();
                let ready: Vec<PathBuf> = pending
                    .iter()
                    .filter(|(_, (_, due))| *due <= now)
                    .map(|(path, _)| path.clone())
                    .collect();
                for path in ready {
                    if let Some((state, _)) = pending.remove(&path)
                        && let Err(err) = state.save_atomic(&path)
                    {
                        tracing::warn!(
                            "failed to persist local UI state to {}: {err:#}",
                            path.display()
                        );
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// Maps active locales (`en`, `de`) and migrates retired locales (`es`, `fr`, `it`, `pl`) to `en`.
pub fn normalize_locale(code: &str) -> &'static str {
    match code.trim().to_ascii_lowercase().as_str() {
        "de" => "de",
        _ => DEFAULT_LOCALE,
    }
}

fn default_schema_version() -> u32 {
    UI_STATE_SCHEMA_VERSION
}

fn default_locale() -> String {
    DEFAULT_LOCALE.to_string()
}

fn default_board_theme() -> String {
    DEFAULT_BOARD_THEME.to_string()
}

fn default_move_preview_arrow_color() -> String {
    neondojo_rules::options::default_move_preview_arrow_color().to_string()
}

fn default_move_preview_arrow_opacity() -> i32 {
    neondojo_rules::options::move_preview_arrow_opacity_bounds().2
}

fn default_extras_tool() -> String {
    DEFAULT_EXTRAS_TOOL.to_string()
}

fn default_sound_pair() -> String {
    SoundPair::ORIGINAL.id.to_owned()
}

fn default_deck_id() -> String {
    ALL_CARDS_DECK.to_string()
}

fn default_true() -> bool {
    true
}

fn default_players_detail_tab() -> String {
    "profile".to_string()
}

fn default_players_all() -> String {
    "all".to_string()
}

fn default_players_ranking_mode() -> String {
    "absolute".to_string()
}

fn default_players_luck_mode() -> String {
    "per_match".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use tempfile::tempdir;

    #[test]
    fn table_preferences_survive_loading_and_saving() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ui-state.json");
        let tables = serde_json::json!({
            "analysis-candidate-table": {
                "widths": {"1": 192},
                "sort": {"column": "3", "descending": true}
            },
            "player-matches-table": {
                "widths": {"0": 148},
                "sort": {"column": "1", "descending": false}
            }
        });
        fs::write(&path, serde_json::json!({"tables": tables}).to_string()).unwrap();
        LocalUiState::load_or_default(&path)
            .save_atomic(&path)
            .unwrap();
        let saved: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(saved["tables"], tables);
    }

    #[test]
    fn sound_pair_survives_relaunch_and_unknown_ids_preserve_other_preferences() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("ui-state.json");
        for (pair, expected) in [
            (None, "original"),
            (Some("spielsaal"), "spielsaal"),
            (Some("retired"), "original"),
        ] {
            let mut state = serde_json::json!({"extras_tool":"sounds","play_sounds":false});
            if let Some(id) = pair {
                state["play_sound_pair"] = id.into();
            }
            fs::write(&path, state.to_string()).unwrap();
            let loaded = LocalUiState::load_or_default(&path);
            assert_eq!(loaded.extras_tool, DEFAULT_EXTRAS_TOOL);
            assert_eq!(loaded.play_sound_pair, expected);
            assert!(!loaded.play_sounds);
        }
    }

    #[test]
    fn round_trip_atomic_persistence_and_sanitization() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("NeonDojo").join("ui-state.json");

        let match_id = Uuid::new_v4();
        let pos_id = Uuid::new_v4();
        let play_id = Uuid::new_v4();
        let job_id = Uuid::new_v4();
        let db_id = Uuid::new_v4();
        let pending_id = Uuid::new_v4();

        let mut state = LocalUiState {
            appearance: CachedAppearance {
                theme: NeonPaletteId::Club,
                mode: ThemeMode::Dark,
            },
            locale: "de".into(),
            board_theme: "bgblitz:cl_green".into(),
            play_sounds: false,
            workspace_selection: Some(WorkspaceSelection {
                match_id,
                game_no: 3,
                position_id: Some(pos_id),
                ply: Some(12),
                decision_no: None,
            }),
            analysis_board_widths: AnalysisBoardWidths {
                default_width: Some(120), // clamped to 320
                overview: Some(820),
                errors: Some(9999), // clamped to 1680
                statistics: None,
                notes: Some(640),
            },
            library: LibraryUiPrefs {
                database_id: db_id.to_string(),
                visible_columns: vec!["white".into(), "black".into()],
                column_order: vec!["white".into(), "black".into()],
                column_widths: BTreeMap::from([("white".into(), 220), ("huge".into(), 9000)]),
                bulk_analysis_jobs: BTreeMap::from([(job_id, Some(db_id))]),
                sidebar_width: Some(280),
                inspector_open: true,
                inspector_width: Some(320),
                ..Default::default()
            },
            positions: PositionsUiPrefs {
                visible_columns: vec!["origin".into(), "loss".into()],
                column_widths: BTreeMap::from([("origin".into(), 140)]),
                show_played: true,
                active_sub_view: Some("decisions".into()),
                decision_visible_columns: vec!["match".into(), "loss".into(), "theme".into()],
                preview_width: Some(480),
            },
            tables: BTreeMap::from([(
                "library-matches".into(),
                TablePreferences {
                    page_size: Some(75),
                    ..TablePreferences::default()
                },
            )]),
            card_preview_width: Some(500),
            study_board_width: Some(860),
            extras_tool: "duels".into(),
            play_session_id: Some(play_id),
            play_history_collapsed: true,
            study: StudyUiPrefs {
                accuracy_goal: Some(90),
                loss_goal_milli: Some(40),
                deck_id: "deck-1".into(),
                practice_round_id: Some("round-9".into()),
                independent_only: true,
                pending_similar_practice: vec![PendingSimilarPractice {
                    store: None,
                    id: pending_id,
                    payload_json: "{\"ok\":true}".into(),
                }],
                active_tab: Some("mistakes".into()),
                selected_player: Some("Alice".into()),
                mistakes_database_id: Some("db-1".into()),
                mistakes_min_loss: Some("0.12".into()),
                mistakes_game_plan: Some("holding".into()),
            },
            ..LocalUiState::default()
        };

        state.save_atomic(&path).expect("atomic save");
        let loaded = LocalUiState::load_or_default(&path);

        assert_eq!(loaded.appearance.theme, NeonPaletteId::Club);
        assert_eq!(loaded.appearance.mode, ThemeMode::Dark);
        assert_eq!(loaded.locale, "de");
        assert_eq!(loaded.analysis_board_widths.default_width, Some(320));
        assert_eq!(loaded.analysis_board_widths.overview, Some(820));
        assert_eq!(loaded.analysis_board_widths.errors, Some(1680));
        assert_eq!(loaded.library.column_widths.get("huge"), Some(&2400));
        assert_eq!(loaded.tables["library-matches"].page_size, Some(75));
        assert_eq!(loaded.card_preview_width, Some(500));
        assert_eq!(loaded.study_board_width, Some(860));
        assert_eq!(loaded.play_session_id, Some(play_id));
        assert!(loaded.play_history_collapsed);
        assert!(loaded.study.independent_only);
        assert_eq!(loaded.study.pending_similar_practice.len(), 1);
        assert_eq!(loaded.study.pending_similar_practice[0].id, pending_id);

        // Retired locale falls back cleanly to English.
        state.locale = "fr".into();
        state.save_atomic(&path).expect("save retired locale");
        let migrated = LocalUiState::load_or_default(&path);
        assert_eq!(migrated.locale, "en");
    }

    #[test]
    fn legacy_unknown_fields_deserialize_cleanly() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("ui-state.json");
        let legacy_json = serde_json::json!({
            "schema_version": 1,
            "locale": "de",
            "board_theme": "walnut",
            "archive_themes_preload": true,
            "library": {
                "database_id": "db-1",
                "show_match_list": true
            },
            "pending_configuration_journal": {
                "base_revision": 7,
                "configuration": { "schema_version": 1 }
            },
            "bootstrap": {
                "custom_themes_dir": "/tmp/custom-themes"
            }
        });
        fs::write(&path, legacy_json.to_string()).expect("write legacy ui-state");

        let loaded = LocalUiState::load_or_default(&path);
        assert_eq!(loaded.locale, "de");
        assert_eq!(loaded.board_theme, "walnut");
        assert_eq!(loaded.library.database_id, "db-1");
        assert!(!loaded.play_history_collapsed);
    }

    #[test]
    fn unrecognized_practice_store_survives_without_matching_a_library() {
        let raw = serde_json::json!({"OtherStore": {"database": "previous"}});
        let store: PracticeStore = serde_json::from_value(raw.clone()).unwrap();
        assert_ne!(store, PracticeStore::Library("previous".into()));
        assert_eq!(serde_json::to_value(store).unwrap(), raw);
    }

    #[test]
    fn corrupt_or_missing_file_returns_default() {
        let dir = tempdir().expect("tempdir");
        let missing = dir.path().join("missing.json");
        assert_eq!(
            LocalUiState::load_or_default(&missing),
            LocalUiState::default()
        );

        let corrupt = dir.path().join("corrupt.json");
        fs::write(&corrupt, "{ not valid json").expect("write corrupt");
        assert_eq!(
            LocalUiState::load_or_default(&corrupt),
            LocalUiState::default()
        );
    }

    #[test]
    fn debounced_background_writer_coalesces_and_flushes_window_bounds() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("debounced-ui-state.json");

        for width in [900u32, 1000, 1100, 1280] {
            let state = LocalUiState {
                card_preview_width: Some(width),
                window_bounds: Some(WindowBoundsPref {
                    x: 120.0,
                    y: 80.0,
                    width: width as f32,
                    height: 840.0,
                    maximized: false,
                }),
                ..LocalUiState::default()
            };
            state.save_debounced(&path);
        }

        LocalUiState::flush_pending_saves();
        let loaded = LocalUiState::load_or_default(&path);
        assert_eq!(loaded.card_preview_width, Some(1280));
        assert_eq!(
            loaded.window_bounds,
            Some(WindowBoundsPref {
                x: 120.0,
                y: 80.0,
                width: 1280.0,
                height: 840.0,
                maximized: false,
            })
        );
    }

    #[test]
    fn saved_board_themes_round_trip_and_sanitize() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("saved-themes-ui-state.json");
        let id_a = Uuid::new_v4();
        let id_b = Uuid::new_v4();
        let state = LocalUiState {
            saved_board_themes: vec![
                SavedBoardTheme {
                    id: id_a,
                    name: "  Club Night  ".into(),
                    board_theme: "walnut".into(),
                    checker_theme: Some("ion".into()),
                    cube_theme: Some("slate".into()),
                    dice_theme: Some("terra-rossa".into()),
                },
                // Duplicate case-insensitive name should be dropped.
                SavedBoardTheme {
                    id: Uuid::new_v4(),
                    name: "club night".into(),
                    board_theme: "forest".into(),
                    checker_theme: None,
                    cube_theme: None,
                    dice_theme: None,
                },
                // Blank name should be dropped.
                SavedBoardTheme {
                    id: Uuid::new_v4(),
                    name: "   ".into(),
                    board_theme: "forest".into(),
                    checker_theme: None,
                    cube_theme: None,
                    dice_theme: None,
                },
                // Blank optional slots normalize to None.
                SavedBoardTheme {
                    id: id_b,
                    name: "Tourney".into(),
                    board_theme: "bgblitz:cl_green".into(),
                    checker_theme: Some(" ".into()),
                    cube_theme: None,
                    dice_theme: Some("match-board".into()),
                },
            ],
            ..LocalUiState::default()
        };

        state.save_atomic(&path).expect("save");
        let loaded = LocalUiState::load_or_default(&path);
        assert_eq!(loaded.saved_board_themes.len(), 2);
        assert_eq!(loaded.saved_board_themes[0].id, id_a);
        assert_eq!(loaded.saved_board_themes[0].name, "Club Night");
        assert!(loaded.saved_board_themes[0].matches_slots(
            "walnut",
            Some("ion"),
            Some("slate"),
            Some("terra-rossa"),
        ));
        assert_eq!(loaded.saved_board_themes[1].id, id_b);
        assert_eq!(loaded.saved_board_themes[1].checker_theme, None);
        assert_eq!(
            loaded.saved_board_themes[1].dice_theme.as_deref(),
            Some("match-board")
        );
    }

    #[test]
    fn legacy_state_without_players_deserializes_with_players_defaults() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("legacy-no-players.json");
        let legacy_json = serde_json::json!({
            "schema_version": 1,
            "locale": "en",
            "board_theme": "forest"
        });
        fs::write(&path, legacy_json.to_string()).expect("write legacy ui-state");

        let loaded = LocalUiState::load_or_default(&path);
        assert_eq!(loaded.players, PlayersUiPrefs::default());
        assert_eq!(loaded.players.detail_tab, "profile");
        assert_eq!(loaded.players.period, "all");
        assert!(!loaded.players.independent_only);
        assert_eq!(loaded.players.dice_phase, "all");
        assert_eq!(loaded.players.database_id, None);
        assert_eq!(loaded.players.format_filter, "all");
        assert_eq!(loaded.players.last_n_matches, None);
        assert_eq!(loaded.players.sidebar_width, None);
        assert_eq!(loaded.players.ranking_mode, "absolute");
        assert!(loaded.players.radar_capped);
        assert_eq!(loaded.players.luck_mode, "per_match");
    }

    #[test]
    fn players_prefs_round_trip_partial_deserialize_and_sanitize() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("players-prefs.json");

        // Partial `players` object preserves defaults for omitted fields.
        fs::write(
            &path,
            serde_json::json!({
                "players": {
                    "detail_tab": "insights",
                    "independent_only": true,
                    "last_n_matches": 25
                }
            })
            .to_string(),
        )
        .expect("write partial players prefs");
        let partial = LocalUiState::load_or_default(&path);
        assert_eq!(partial.players.detail_tab, "insights");
        assert!(partial.players.independent_only);
        assert_eq!(partial.players.last_n_matches, Some(25));
        assert!(partial.players.radar_capped);
        assert_eq!(partial.players.ranking_mode, "absolute");
        assert_eq!(partial.players.luck_mode, "per_match");

        // Full round-trip + sanitization of invalid / out-of-range fields.
        let state = LocalUiState {
            players: PlayersUiPrefs {
                xg_folder: Some(PathBuf::from("/tmp/XG test")),
                training_views: vec![],
                detail_tab: "stats".into(),
                period: "quarter".into(),
                independent_only: true,
                rating_profile: None,
                dice_phase: "contact".into(),
                database_id: Some("  db-42  ".into()),
                format_filter: "money".into(),
                last_n_matches: Some(50),
                sidebar_width: Some(900.0), // clamped to 640.0
                ranking_mode: "impact".into(),
                radar_capped: false,
                luck_mode: "cumulative".into(),
            },
            ..LocalUiState::default()
        };
        state.save_atomic(&path).expect("save players prefs");
        let loaded = LocalUiState::load_or_default(&path);
        assert_eq!(
            loaded.players.xg_folder.as_deref(),
            Some(Path::new("/tmp/XG test"))
        );
        assert_eq!(loaded.players.detail_tab, "stats");
        assert_eq!(loaded.players.period, "quarter");
        assert!(loaded.players.independent_only);
        assert_eq!(loaded.players.dice_phase, "contact");
        assert_eq!(loaded.players.database_id.as_deref(), Some("db-42"));
        assert_eq!(loaded.players.format_filter, "money");
        assert_eq!(loaded.players.last_n_matches, Some(50));
        assert_eq!(loaded.players.sidebar_width, Some(640.0));
        assert_eq!(loaded.players.ranking_mode, "impact");
        assert!(!loaded.players.radar_capped);
        assert_eq!(loaded.players.luck_mode, "cumulative");

        // Invalid enum values, blank database_id, zero last_n_matches, and NaN width sanitize cleanly.
        let mut invalid = PlayersUiPrefs {
            xg_folder: None,
            training_views: vec![],
            detail_tab: "bogus".into(),
            period: "forever".into(),
            independent_only: false,
            rating_profile: None,
            dice_phase: "unknown".into(),
            database_id: Some("   ".into()),
            format_filter: "weird".into(),
            last_n_matches: Some(0),
            sidebar_width: Some(f32::NAN),
            ranking_mode: "invalid".into(),
            radar_capped: true,
            luck_mode: "invalid".into(),
        };
        invalid.sanitize();
        assert_eq!(invalid, PlayersUiPrefs::default());
    }

    #[test]
    fn legacy_study_prefs_without_new_fields_deserialize_and_round_trip() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("legacy_study_ui_state.json");
        std::fs::write(
            &path,
            r#"{"study":{"deck_id":"all","independent_only":true}}"#,
        )
        .expect("write legacy study json");

        let legacy = LocalUiState::load_or_default(&path);
        assert_eq!(legacy.study.deck_id, "all");
        assert!(legacy.study.independent_only);
        assert_eq!(legacy.study.active_tab, None);
        assert_eq!(legacy.study.selected_player, None);
        assert_eq!(legacy.study.mistakes_database_id, None);
        assert_eq!(legacy.study.mistakes_min_loss, None);
        assert_eq!(legacy.study.mistakes_game_plan, None);

        let updated = LocalUiState {
            study: StudyUiPrefs {
                accuracy_goal: Some(90),
                loss_goal_milli: Some(40),
                deck_id: "all".into(),
                practice_round_id: None,
                independent_only: false,
                pending_similar_practice: Vec::new(),
                active_tab: Some("mistakes".into()),
                selected_player: Some("Alice".into()),
                mistakes_database_id: Some("db-7".into()),
                mistakes_min_loss: Some("0.10".into()),
                mistakes_game_plan: Some("race".into()),
            },
            ..LocalUiState::default()
        };
        updated.save_atomic(&path).expect("save study prefs");
        let loaded = LocalUiState::load_or_default(&path);
        assert_eq!(loaded.study.active_tab.as_deref(), Some("mistakes"));
        assert_eq!(loaded.study.selected_player.as_deref(), Some("Alice"));
        assert_eq!(loaded.study.mistakes_database_id.as_deref(), Some("db-7"));
        assert_eq!(loaded.study.mistakes_min_loss.as_deref(), Some("0.10"));
        assert_eq!(loaded.study.mistakes_game_plan.as_deref(), Some("race"));
    }
}
