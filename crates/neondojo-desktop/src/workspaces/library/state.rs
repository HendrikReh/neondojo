//! Pure domain state, column layout preferences, selection caps, filter
//! mapping, bulk-analysis progress tracking, and formatting helpers for the
//! native GPUI Match Library workspace.

use crate::events::WorkspaceEvent;
use crate::local_state::LibraryUiPrefs;
use crate::ui::filter_chips::AppliedFilterChip;
use chrono::{DateTime, NaiveDate, Utc};
use gpui_kit::SharedString;
use neondojo::annotations::{AnnotationHit, AnnotationKind, SearchQuery as AnnotationSearchQuery};
use neondojo::databases::LibraryBulkJobStatus;
use neondojo::databases::{
    ActionResponse, Database, DatabaseMatch, LibraryActionErrorCode, LibraryOccurrence,
    LibraryQuery,
};
use neondojo::duplicate_matches::DuplicateMatchGroup;
use neondojo::model::{ImportWarning, ImportWarningKind, Job};
use neondojo::play::{BOT_DATABASE_ID, PAUSED_MATCHES_DATABASE_ID, PlayMode};
use neondojo_i18n::{I18n, Locale, Param, format_datetime_medium_local, format_naive_date_medium};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;

/// System database UUID for Engine Duels (`backend/src/engine_matches/runner.rs`).
pub const ENGINE_DUELS_DATABASE_ID: Uuid = Uuid::from_u128(5);

/// Maximum number of matches selectable across pages for batch operations.
pub const MAX_SELECTION: usize = 100;
/// Maximum number of matches allowed in a single export action.
pub const MAX_EXPORT_SELECTION: usize = 50;
/// Maximum combined export payload size enforced by the backend (64 MiB).
pub const MAX_EXPORT_BYTES: usize = 64 * 1024 * 1024;
/// Default page size for annotation / notes search.
pub const NOTES_PAGE_SIZE: usize = 20;
/// Default group page size for the cursor-paged duplicate match finder.
pub const DUPLICATES_PAGE_SIZE: usize = 50;
/// Maximum clamped column width in logical pixels (mirrors `LocalUiState`).
pub const MAX_COLUMN_WIDTH: u32 = 2400;

/// Succeeded batch item statuses returned by `BackendFacade::apply_library_action`.
const SUCCEEDED_ACTION_STATUSES: &[&str] = &[
    "copied",
    "moved",
    "deleted",
    "tagged",
    "same_database",
    "duplicate",
];

/// Explicit clone helper for `neondojo::databases::LibraryOccurrence`.
pub fn clone_occurrence(occ: &LibraryOccurrence) -> LibraryOccurrence {
    LibraryOccurrence {
        id: occ.id,
        game_no: occ.game_no,
        move_no: occ.move_no,
        database_name: occ.database_name.clone(),
    }
}

/// Explicit clone helper for `neondojo::databases::DatabaseMatch` (which does not derive `Clone`).
pub fn clone_database_match(m: &DatabaseMatch) -> DatabaseMatch {
    DatabaseMatch {
        source_revision: m.source_revision,
        analysis_id: m.analysis_id.clone(),
        analysis_revision: m.analysis_revision.clone(),
        review_state: m.review_state,
        occurrence: m.occurrence.as_ref().map(clone_occurrence),
        player_sides: m.player_sides.clone(),
        opponent_player_id: m.opponent_player_id,
        id: m.id,
        source_available: m.source_available,
        play_session_id: m.play_session_id,
        play_paused: m.play_paused,
        study_report_id: m.study_report_id,
        play_phase: m.play_phase.clone(),
        play_mode: m.play_mode,
        play_assisted: m.play_assisted,
        match_no: m.match_no,
        filename: m.filename.clone(),
        format: m.format.clone(),
        white: m.white.clone(),
        black: m.black.clone(),
        white_player_id: m.white_player_id,
        black_player_id: m.black_player_id,
        match_length: m.match_length,
        position_count: m.position_count,
        created_at: m.created_at,
        database_id: m.database_id,
        display_name: m.display_name.clone(),
        played_on: m.played_on,
        tournament: m.tournament.clone(),
        round: m.round.clone(),
        place: m.place.clone(),
        result_state: m.result_state.clone(),
        white_score: m.white_score,
        black_score: m.black_score,
        white_pr: m.white_pr,
        black_pr: m.black_pr,
        white_pr_override: m.white_pr_override,
        black_pr_override: m.black_pr_override,
        white_net_luck: m.white_net_luck,
        black_net_luck: m.black_net_luck,
        pr_method: m.pr_method.clone(),
        pr_profile: m.pr_profile.clone(),
        analysis_status: m.analysis_status.clone(),
        game_count: m.game_count,
        import_warning_count: m.import_warning_count,
        tags: m.tags.clone(),
        comment: m.comment.clone(),
        annotation_version: m.annotation_version,
        version: m.version,
    }
}

/// Validates a 14-character GNUbg Position ID (`/^[A-Za-z0-9+/]{14}$/`).
pub fn is_valid_position_id(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.len() == 14
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

/// Parses a Library date filter. Accepts ISO `YYYY-MM-DD` and the date
/// formats of both app languages: German `D.M.YYYY` and English `M/D/YYYY`.
/// The separator tells them apart; the year must have four digits.
pub fn parse_filter_date(raw: &str) -> Option<NaiveDate> {
    let trimmed = raw.trim();
    let (sep, year_first) = if trimmed.contains('-') {
        ('-', true)
    } else if trimmed.contains('.') {
        ('.', false)
    } else if trimmed.contains('/') {
        ('/', false)
    } else {
        return None;
    };
    let parts: Vec<&str> = trimmed.split(sep).collect();
    let [first, second, third] = parts.as_slice() else {
        return None;
    };
    let digits = |s: &str, len: std::ops::RangeInclusive<usize>| {
        (len.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<u32>().ok())
            .flatten()
    };
    let (year, month, day) = match (sep, year_first) {
        ('-', true) => (
            digits(first, 4..=4)?,
            digits(second, 1..=2)?,
            digits(third, 1..=2)?,
        ),
        ('.', _) => (
            digits(third, 4..=4)?,
            digits(second, 1..=2)?,
            digits(first, 1..=2)?,
        ),
        _ => (
            digits(third, 4..=4)?,
            digits(first, 1..=2)?,
            digits(second, 1..=2)?,
        ),
    };
    NaiveDate::from_ymd_opt(i32::try_from(year).ok()?, month, day)
}

/// Returns true if a database may receive imported, copied, or moved matches.
pub fn accepts_library_matches(database_id: Uuid) -> bool {
    database_id != PAUSED_MATCHES_DATABASE_ID && database_id != ENGINE_DUELS_DATABASE_ID
}

/// Returns true if a database can be emptied (`Empty database` action on non-paused system DBs).
pub fn can_empty_database(db: &Database) -> bool {
    db.is_system && db.id != PAUSED_MATCHES_DATABASE_ID && db.match_count > 0
}

/// Returns true if a database can be permanently deleted (user databases only).
pub fn can_delete_database(db: &Database) -> bool {
    !db.is_system
}

/// Translates seeded collection labels without changing stored names or user renames.
pub fn database_display_name(db: &Database, locale: Locale) -> String {
    const MY_MATCHES_ID: Uuid = Uuid::from_u128(1);
    let key = match db.id {
        PAUSED_MATCHES_DATABASE_ID => "pausedMatches",
        BOT_DATABASE_ID => "botMatches",
        ENGINE_DUELS_DATABASE_ID if db.name == "Engine Duels" => "engineDuels",
        MY_MATCHES_ID if db.name == "My matches" => "myMatches",
        _ if db.is_default && db.name == "Unsorted" => "unsorted",
        _ => return db.name.clone(),
    };
    I18n::t(locale, "library", key).to_string()
}

/// Localize the original seed without changing stored data or user descriptions.
pub(super) fn database_description(db: &Database, locale: Locale) -> &str {
    let description = db.description.trim();
    if db.is_system && db.is_default && description == "Matches ohne konkrete Zuordnung" {
        I18n::t(locale, "library", "unsortedDescription")
    } else {
        description
    }
}

/// Builds the sidebar tooltip for a database.
pub fn database_tooltip(db: &Database, locale: Locale) -> Option<String> {
    let description = database_description(db, locale);
    let repeats_name = description.eq_ignore_ascii_case(db.name.trim());
    let default_description = if db.id == PAUSED_MATCHES_DATABASE_ID {
        I18n::t(locale, "library", "pausedMatchesDescription")
    } else if db.id == BOT_DATABASE_ID {
        I18n::t(locale, "library", "botMatchesDescription")
    } else {
        ""
    };
    let effective_desc = if !description.is_empty() && !repeats_name {
        description
    } else {
        default_description
    };

    let mut parts = Vec::new();
    if db.is_system {
        parts.push(I18n::t(locale, "library", "systemDatabase"));
    }
    if !effective_desc.is_empty() {
        parts.push(effective_desc);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    }
}

/// Returns true when a match represents an unfinished Competition play session.
pub fn is_unfinished_competition(m: &DatabaseMatch) -> bool {
    m.play_mode == Some(PlayMode::Competition)
        && m.play_session_id.is_some()
        && m.play_phase.as_deref() != Some("match_over")
        && !(m.match_length == 0 && m.play_phase.as_deref() == Some("game_over"))
}

/// Returns true if a new whole-match analysis job can be submitted for `m`.
pub fn can_analyze_match(m: &DatabaseMatch) -> bool {
    m.source_available && !m.play_paused && !is_unfinished_competition(m)
}

/// Returns true if PR values may be displayed for `m`.
pub fn can_show_match_pr(m: &DatabaseMatch) -> bool {
    !m.play_assisted
        && (m.play_mode.is_none() || m.play_mode == Some(PlayMode::Competition))
        && !is_unfinished_competition(m)
}

/// Returns true if the PR column should show a warning badge (partial analysis or import warnings).
pub fn has_pr_warning(m: &DatabaseMatch) -> bool {
    m.import_warning_count > 0 || m.analysis_status.as_deref() == Some("partial")
}

/// Returns the resumable play session ID when the single-match "Resume match" button applies.
pub fn resumable_session_id(m: &DatabaseMatch) -> Option<Uuid> {
    let session_id = m.play_session_id?;
    if m.play_paused
        || (m.play_phase.as_deref() != Some("match_over")
            && !(m.match_length == 0 && m.play_phase.as_deref() == Some("game_over")))
    {
        Some(session_id)
    } else {
        None
    }
}

/// Authoritative row-click routing invariant for Match Library:
///
/// Paused matches and unfinished Competition rows **MUST** emit
/// [`WorkspaceEvent::OpenPlaySession`] with `resume: true` (never Analysis).
/// All other rows open in Analysis, preserving occurrence context when present.
pub fn row_open_event(m: &DatabaseMatch) -> WorkspaceEvent {
    if (m.play_paused || is_unfinished_competition(m))
        && let Some(session_id) = m.play_session_id
    {
        return WorkspaceEvent::OpenPlaySession {
            session_id,
            resume: true,
        };
    }

    WorkspaceEvent::OpenMatchInAnalysis {
        match_id: m.id,
        game_no: m.occurrence.as_ref().map(|o| o.game_no),
        position_id: m.occurrence.as_ref().map(|o| o.id),
        decision_no: None,
    }
}

pub(super) fn review_label(
    state: neondojo::databases::ReviewState,
    locale: Locale,
) -> &'static str {
    use neondojo::databases::ReviewState::*;
    I18n::t(
        locale,
        "library",
        match state {
            New => "queueNew",
            Reviewing => "queueReviewing",
            Reviewed => "queueReviewed",
            Revisit => "queueRevisit",
        },
    )
}

pub(super) fn restore_row(
    rows: &[DatabaseMatch],
    index: Option<usize>,
    next: &[DatabaseMatch],
) -> Option<usize> {
    let row = rows.get(index?)?;
    next.iter().position(|m| {
        m.id == row.id
            && m.occurrence.as_ref().map(|o| o.id) == row.occurrence.as_ref().map(|o| o.id)
    })
}

/// Unique row key distinguishing multiple position occurrences within one match.
pub fn library_row_key(m: &DatabaseMatch) -> String {
    match &m.occurrence {
        Some(occ) => format!("{}:{}", m.id, occ.id),
        None => m.id.to_string(),
    }
}

/// Localized analysis status label matching `libraryAnalysisStatus`.
pub fn format_library_analysis_status(status: Option<&str>, locale: Locale) -> &'static str {
    let key = match status {
        Some("imported") => "importedFile",
        Some("completed") => "completed",
        Some("queued") => "queued",
        Some("running") => "running",
        Some("failed") => "failed",
        Some("partial") => "partial",
        Some("missing") => "notFound",
        _ => "noAnalysis",
    };
    I18n::t(locale, "library", key)
}

/// Localized play-mode & assistance badge label.
pub fn format_play_mode(mode: PlayMode, assisted: bool, locale: Locale) -> String {
    let mode_key = match mode {
        PlayMode::Competition => "competition",
        PlayMode::Training => "training",
        PlayMode::Coach => "coach",
        PlayMode::Tutor => "tutor",
    };
    let assist_key = if assisted { "assisted" } else { "independent" };
    format!(
        "{} · {}",
        I18n::t(locale, "play-mode", mode_key),
        I18n::t(locale, "play-mode", assist_key)
    )
}

/// Formats a numeric PR with two decimal places using the locale's decimal separator.
pub fn format_pr(value: Option<f64>, locale: Locale) -> String {
    match value {
        Some(v) if v.is_finite() => {
            let formatted = format!("{v:.2}");
            if locale.decimal_separator() == ',' {
                formatted.replace('.', ",")
            } else {
                formatted
            }
        }
        _ => "—".to_string(),
    }
}

/// Formats a signed net luck value (e.g. `+1.42` / `-0.85`) using the locale's decimal separator.
pub fn format_luck(value: Option<f64>, locale: Locale) -> String {
    match value {
        Some(v) if v.is_finite() => neondojo_i18n::format_signed_decimal(locale, v, 2, 2),
        _ => "—".to_string(),
    }
}

/// Formats both sides' net luck into one compact cell (`+1.42 / -1.42`).
pub fn format_match_luck_pair(white: Option<f64>, black: Option<f64>, locale: Locale) -> String {
    match (white, black) {
        (Some(w), Some(b)) if w.is_finite() && b.is_finite() => format!(
            "{} / {}",
            neondojo_i18n::format_signed_decimal(locale, w, 2, 2),
            neondojo_i18n::format_signed_decimal(locale, b, 2, 2),
        ),
        (Some(w), _) if w.is_finite() => neondojo_i18n::format_signed_decimal(locale, w, 2, 2),
        (_, Some(b)) if b.is_finite() => neondojo_i18n::format_signed_decimal(locale, b, 2, 2),
        _ => "—".to_string(),
    }
}

/// Formats a match date as ISO text at its recorded precision.
pub fn format_match_date(date: Option<neondojo::databases::MatchDate>) -> String {
    date.map_or_else(|| "—".to_string(), |date| date.to_string())
}

/// Formats an imported timestamp (`YYYY-MM-DD`) cleanly for dense table display.
pub fn format_utc_date(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%d").to_string()
}

/// Formats an [`ImportWarning`] into localized user-facing copy.
pub fn format_import_warning(warning: &ImportWarning, locale: Locale) -> String {
    let game = warning.game_no.to_string();
    let ply = warning.source_ply.unwrap_or(1).to_string();
    let line = warning.source_line.unwrap_or(1).to_string();
    let text = warning.source_text.as_deref().unwrap_or("");
    match warning.kind {
        ImportWarningKind::IllegalPlayReplaced => I18n::format(
            locale,
            "library",
            "importWarningIllegalPlay",
            &[
                ("game", Param::from(game.as_str())),
                ("ply", Param::from(ply.as_str())),
            ],
        ),
        ImportWarningKind::CustomStartPosition => I18n::format(
            locale,
            "library",
            "importWarningCustomStart",
            &[("game", Param::from(game.as_str()))],
        ),
        ImportWarningKind::UnfinishedGame => I18n::format(
            locale,
            "library",
            "importWarningUnfinishedGame",
            &[("game", Param::from(game.as_str()))],
        ),
        ImportWarningKind::IllegalPlayTruncated => I18n::format(
            locale,
            "library",
            "importWarningIllegalTruncated",
            &[
                ("game", Param::from(game.as_str())),
                ("ply", Param::from(ply.as_str())),
                ("line", Param::from(line.as_str())),
                ("text", Param::from(text)),
            ],
        ),
        ImportWarningKind::UnreadablePlayTruncated => I18n::format(
            locale,
            "library",
            "importWarningUnreadableTruncated",
            &[
                ("game", Param::from(game.as_str())),
                ("ply", Param::from(ply.as_str())),
                ("line", Param::from(line.as_str())),
                ("text", Param::from(text)),
            ],
        ),
        ImportWarningKind::ScoreMismatch => {
            let recorded = warning
                .recorded_score
                .map(|s| format!("{}–{}", s[0], s[1]))
                .unwrap_or_else(|| "—".into());
            let expected = warning
                .expected_score
                .map(|s| format!("{}–{}", s[0], s[1]))
                .unwrap_or_else(|| "—".into());
            I18n::format(
                locale,
                "library",
                "importWarningScoreMismatch",
                &[
                    ("game", Param::from(game.as_str())),
                    ("line", Param::from(line.as_str())),
                    ("recorded", Param::from(recorded.as_str())),
                    ("expected", Param::from(expected.as_str())),
                ],
            )
        }
    }
}

// ── Toggleable / Reorderable / Resizable Table Columns ────────────────────

/// All toggleable data columns in the Match Library table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LibraryDataColumn {
    Id,
    DisplayName,
    White,
    WhitePr,
    Black,
    BlackPr,
    PlayMode,
    MatchLength,
    Score,
    GameCount,
    PlayedAt,
    CreatedAt,
    Format,
    Tournament,
    Round,
    Place,
    PositionCount,
    AnalysisStatus,
    NetLuck,
    Tags,
    Comment,
}

impl LibraryDataColumn {
    /// Canonical order of all data columns.
    pub const ALL: &'static [Self] = &[
        Self::Id,
        Self::White,
        Self::WhitePr,
        Self::Black,
        Self::BlackPr,
        Self::PlayMode,
        Self::MatchLength,
        Self::Score,
        Self::GameCount,
        Self::PlayedAt,
        Self::CreatedAt,
        Self::DisplayName,
        Self::Format,
        Self::Tournament,
        Self::Round,
        Self::Place,
        Self::PositionCount,
        Self::AnalysisStatus,
        Self::NetLuck,
        Self::Tags,
        Self::Comment,
    ];

    /// Default visible columns (`PlayMode` is hidden in general databases and
    /// auto-shown in `Bot Matches` and `Paused Matches`).
    pub const DEFAULT_VISIBLE: &'static [Self] = &[
        Self::Id,
        Self::White,
        Self::WhitePr,
        Self::Black,
        Self::BlackPr,
        Self::MatchLength,
        Self::Score,
        Self::PlayedAt,
        Self::CreatedAt,
        Self::PositionCount,
        Self::AnalysisStatus,
        Self::Tags,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Id => "id",
            Self::DisplayName => "name",
            Self::White => "white",
            Self::WhitePr => "white_pr",
            Self::Black => "black",
            Self::BlackPr => "black_pr",
            Self::PlayMode => "play_mode",
            Self::MatchLength => "match_length",
            Self::Score => "score",
            Self::GameCount => "game_count",
            Self::PlayedAt => "played_at",
            Self::CreatedAt => "created_at",
            Self::Format => "format",
            Self::Tournament => "tournament",
            Self::Round => "round",
            Self::Place => "place",
            Self::PositionCount => "position_count",
            Self::AnalysisStatus => "analysis_status",
            Self::NetLuck => "white_net_luck",
            Self::Tags => "tags",
            Self::Comment => "comment",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|c| c.id() == id)
    }

    pub const fn is_numeric(self) -> bool {
        matches!(
            self,
            Self::Id
                | Self::WhitePr
                | Self::BlackPr
                | Self::MatchLength
                | Self::Score
                | Self::GameCount
                | Self::PositionCount
                | Self::NetLuck
        )
    }

    pub const fn min_width(self) -> u32 {
        match self {
            Self::Id | Self::MatchLength => 44,
            Self::Format | Self::GameCount | Self::Round => 52,
            Self::WhitePr | Self::BlackPr | Self::Score => 58,
            Self::White | Self::Black => 60,
            Self::PlayedAt
            | Self::CreatedAt
            | Self::Tournament
            | Self::Place
            | Self::PositionCount
            | Self::AnalysisStatus => 70,
            Self::NetLuck => 80,
            Self::DisplayName | Self::PlayMode => 90,
            Self::Tags | Self::Comment => 96,
        }
    }

    pub const fn default_width(self) -> u32 {
        match self {
            Self::Id => 60,
            Self::DisplayName => 180,
            Self::White | Self::Black => 180,
            Self::WhitePr | Self::BlackPr => 78,
            Self::PlayMode => 164,
            Self::MatchLength => 76,
            Self::Score => 76,
            Self::GameCount => 68,
            Self::PlayedAt | Self::CreatedAt => 100,
            Self::Format => 68,
            Self::Tournament | Self::Place => 140,
            Self::Round => 80,
            Self::PositionCount => 88,
            Self::AnalysisStatus => 136,
            Self::NetLuck => 112,
            Self::Tags => 160,
            Self::Comment => 220,
        }
    }

    /// Server-side `LibraryQuery::sort` key.
    pub const fn sort_key(self) -> Option<&'static str> {
        Some(self.id())
    }

    /// Compact header label shown in table column headers.
    pub fn header_label(self, locale: Locale) -> String {
        match self {
            Self::Id => "ID".to_string(),
            Self::DisplayName => I18n::t(locale, "library", "matchName").to_string(),
            Self::White => I18n::t(locale, "library", "white").to_string(),
            Self::WhitePr | Self::BlackPr => "PR".to_string(),
            Self::Black => I18n::t(locale, "library", "black").to_string(),
            Self::PlayMode => I18n::t(locale, "play-mode", "mode").to_string(),
            Self::MatchLength => I18n::t(locale, "library", "length").to_string(),
            Self::Score => I18n::t(locale, "library", "result").to_string(),
            Self::GameCount => I18n::t(locale, "library", "games").to_string(),
            Self::PlayedAt => I18n::t(locale, "library", "played").to_string(),
            Self::CreatedAt => I18n::t(locale, "library", "imported").to_string(),
            Self::Format => I18n::t(locale, "library", "format").to_string(),
            Self::Tournament => I18n::t(locale, "library", "tournament").to_string(),
            Self::Round => I18n::t(locale, "library", "round").to_string(),
            Self::Place => I18n::t(locale, "library", "place").to_string(),
            Self::PositionCount => I18n::t(locale, "workspace", "positions").to_string(),
            Self::AnalysisStatus => I18n::t(locale, "library", "analysis").to_string(),
            Self::NetLuck => I18n::t(locale, "library", "netLuck").to_string(),
            Self::Tags => I18n::t(locale, "library", "tags").to_string(),
            Self::Comment => I18n::t(locale, "library", "comment").to_string(),
        }
    }

    /// Descriptive column name used in the column picker, tooltips, and hidden-sort badge.
    pub fn picker_label(self, locale: Locale) -> String {
        match self {
            Self::WhitePr => format!("{} · PR", I18n::t(locale, "library", "white")),
            Self::BlackPr => format!("{} · PR", I18n::t(locale, "library", "black")),
            _ => self.header_label(locale),
        }
    }
}

/// The 3 dynamic columns prepended when a GNUbg Position ID search is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OccurrenceColumn {
    Database,
    Game,
    Move,
}

impl OccurrenceColumn {
    pub const ALL: &'static [Self] = &[Self::Database, Self::Game, Self::Move];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Database => "occurrence_database",
            Self::Game => "occurrence_game",
            Self::Move => "occurrence_move",
        }
    }

    pub const fn sort_key(self) -> &'static str {
        self.id()
    }

    pub const fn min_width(self) -> u32 {
        match self {
            Self::Database => 70,
            Self::Game | Self::Move => 44,
        }
    }

    pub const fn default_width(self) -> u32 {
        match self {
            Self::Database => 160,
            Self::Game | Self::Move => 70,
        }
    }

    pub fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::Database => I18n::t(locale, "library", "database"),
            Self::Game => I18n::t(locale, "library", "game"),
            Self::Move => I18n::t(locale, "library", "sourceMove"),
        }
    }
}

/// Manages visibility, ordering, and widths of the 15 library columns + 3 occurrence columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnLayoutState {
    visible: BTreeSet<LibraryDataColumn>,
    order: Vec<LibraryDataColumn>,
    widths: BTreeMap<String, u32>,
}

impl Default for ColumnLayoutState {
    fn default() -> Self {
        Self {
            visible: LibraryDataColumn::DEFAULT_VISIBLE.iter().copied().collect(),
            order: LibraryDataColumn::ALL.to_vec(),
            widths: BTreeMap::new(),
        }
    }
}

impl ColumnLayoutState {
    pub(super) fn preset(name: &str) -> Self {
        use LibraryDataColumn::*;
        let cols: &[_] = match name {
            "review" => &[
                Id,
                White,
                WhitePr,
                Black,
                BlackPr,
                Score,
                MatchLength,
                AnalysisStatus,
            ],
            "organize" => &[
                Id,
                DisplayName,
                White,
                Black,
                PlayedAt,
                Tournament,
                Format,
                Tags,
            ],
            _ => return Self::default(),
        };
        let mut order = cols.to_vec();
        order.extend(
            LibraryDataColumn::ALL
                .iter()
                .filter(|col| !cols.contains(col)),
        );
        Self {
            visible: cols.iter().copied().collect(),
            order,
            widths: BTreeMap::new(),
        }
    }

    pub(super) fn custom_width(&self, id: &str) -> bool {
        self.widths.contains_key(id)
    }

    /// Restores column layout from persisted [`LibraryUiPrefs`], enforcing
    /// canonical fallbacks and minimum-1 visibility.
    pub fn from_prefs(prefs: &LibraryUiPrefs) -> Self {
        let mut visible: BTreeSet<LibraryDataColumn> = prefs
            .visible_columns
            .iter()
            .filter_map(|id| LibraryDataColumn::from_id(id))
            .collect();
        if visible.is_empty() {
            visible = LibraryDataColumn::DEFAULT_VISIBLE.iter().copied().collect();
        }

        let mut order = Vec::with_capacity(LibraryDataColumn::ALL.len());
        let mut seen = BTreeSet::new();
        for id in &prefs.column_order {
            if let Some(col) = LibraryDataColumn::from_id(id)
                && seen.insert(col)
            {
                order.push(col);
            }
        }
        for &col in LibraryDataColumn::ALL {
            if seen.insert(col) {
                order.push(col);
            }
        }

        let mut widths = BTreeMap::new();
        for (key, &w) in &prefs.column_widths {
            let min = LibraryDataColumn::from_id(key)
                .map(LibraryDataColumn::min_width)
                .or_else(|| {
                    OccurrenceColumn::ALL
                        .iter()
                        .find(|c| c.id() == key)
                        .map(|c| c.min_width())
                })
                .unwrap_or(24);
            widths.insert(key.clone(), w.clamp(min, MAX_COLUMN_WIDTH));
        }

        Self {
            visible,
            order,
            widths,
        }
    }

    /// Writes column layout back into [`LibraryUiPrefs`].
    pub fn write_to_prefs(&self, prefs: &mut LibraryUiPrefs) {
        prefs.visible_columns = self
            .ordered_visible()
            .into_iter()
            .map(|c| c.id().to_string())
            .collect();
        prefs.column_order = self.order.iter().map(|c| c.id().to_string()).collect();
        prefs.column_widths = self.widths.clone();
    }

    pub fn order(&self) -> &[LibraryDataColumn] {
        &self.order
    }

    pub fn is_visible(&self, col: LibraryDataColumn) -> bool {
        self.visible.contains(&col)
    }

    /// Returns visible columns in the user's chosen order.
    pub fn ordered_visible(&self) -> Vec<LibraryDataColumn> {
        self.order
            .iter()
            .copied()
            .filter(|c| self.visible.contains(c))
            .collect()
    }

    /// Returns visible columns for the active database, auto-showing `PlayMode`
    /// inside `Bot Matches` and `Paused Matches` even when hidden by default.
    pub fn ordered_visible_for_database(
        &self,
        database_id: Option<Uuid>,
    ) -> Vec<LibraryDataColumn> {
        let auto_play_mode = matches!(
            database_id,
            Some(BOT_DATABASE_ID) | Some(PAUSED_MATCHES_DATABASE_ID)
        );
        self.order
            .iter()
            .copied()
            .filter(|&c| {
                self.visible.contains(&c) || (auto_play_mode && c == LibraryDataColumn::PlayMode)
            })
            .collect()
    }

    /// Toggles visibility of a column, enforcing that at least 1 data column remains visible.
    pub fn toggle_visible(&mut self, col: LibraryDataColumn, checked: bool) -> bool {
        if checked {
            self.visible.insert(col)
        } else if self.visible.len() <= 1 && self.visible.contains(&col) {
            false
        } else {
            self.visible.remove(&col)
        }
    }

    /// Moves a column left (`delta = -1`) or right (`delta = 1`) in the column order.
    pub fn move_column(&mut self, col: LibraryDataColumn, delta: isize) -> bool {
        let Some(idx) = self.order.iter().position(|&c| c == col) else {
            return false;
        };
        let target = idx as isize + delta;
        if target < 0 || target >= self.order.len() as isize {
            return false;
        }
        self.order.swap(idx, target as usize);
        true
    }

    pub fn show_all(&mut self) {
        self.visible = LibraryDataColumn::ALL.iter().copied().collect();
    }

    pub fn reset_defaults(&mut self) {
        self.visible = LibraryDataColumn::DEFAULT_VISIBLE.iter().copied().collect();
        self.order = LibraryDataColumn::ALL.to_vec();
    }

    pub fn reset_widths(&mut self) {
        self.widths.clear();
    }

    pub fn has_custom_widths(&self) -> bool {
        !self.widths.is_empty()
    }

    pub fn selection_width(&self) -> u32 {
        self.widths
            .get("select")
            .copied()
            .unwrap_or(34)
            .clamp(34, MAX_COLUMN_WIDTH)
    }

    pub fn width_of(&self, col: LibraryDataColumn) -> u32 {
        self.widths
            .get(col.id())
            .copied()
            .unwrap_or_else(|| col.default_width())
            .clamp(col.min_width(), MAX_COLUMN_WIDTH)
    }

    pub fn width_of_occurrence(&self, col: OccurrenceColumn) -> u32 {
        self.widths
            .get(col.id())
            .copied()
            .unwrap_or_else(|| col.default_width())
            .clamp(col.min_width(), MAX_COLUMN_WIDTH)
    }

    pub fn set_width(&mut self, col_id: &str, min_width: u32, width: u32) {
        self.widths
            .insert(col_id.to_string(), width.clamp(min_width, MAX_COLUMN_WIDTH));
    }

    pub fn adjust_width(&mut self, col: LibraryDataColumn, delta: i32) {
        let current = self.width_of(col) as i32;
        let next = (current + delta).max(col.min_width() as i32) as u32;
        self.set_width(col.id(), col.min_width(), next);
    }

    pub fn adjust_occurrence_width(&mut self, col: OccurrenceColumn, delta: i32) {
        let current = self.width_of_occurrence(col) as i32;
        let next = (current + delta).max(col.min_width() as i32) as u32;
        self.set_width(col.id(), col.min_width(), next);
    }

    /// Returns true if the active sort key targets a currently hidden data column.
    pub fn is_sort_column_hidden(&self, sort: &str, has_occurrences: bool) -> bool {
        if has_occurrences && OccurrenceColumn::ALL.iter().any(|c| c.sort_key() == sort) {
            return false;
        }
        match LibraryDataColumn::from_id(sort) {
            Some(col) => !self.visible.contains(&col),
            None => false,
        }
    }

    /// Human-readable label for a sort key (used by the hidden-sort badge).
    pub fn sort_label(sort: &str, locale: Locale) -> String {
        if let Some(occ) = OccurrenceColumn::ALL.iter().find(|c| c.sort_key() == sort) {
            return occ.label(locale).to_string();
        }
        if let Some(col) = LibraryDataColumn::from_id(sort) {
            return col.picker_label(locale);
        }
        sort.to_string()
    }
}

// ── Mutually Exclusive Accordion Search Panels ───────────────────────────────

/// The 4 mutually-exclusive search/tool panels above the library table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SearchPanelKind {
    Filters,
    Notes,
    Position,
    Duplicates,
}

/// Toggles an accordion panel: clicking the active panel collapses it; clicking
/// another panel switches directly to it while preserving all panel drafts.
pub fn toggle_search_panel(current: &mut Option<SearchPanelKind>, target: SearchPanelKind) {
    if *current == Some(target) {
        *current = None;
    } else {
        *current = Some(target);
    }
}

// ── Sort & Filter State ──────────────────────────────────────────────────────

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Asc,
    #[default]
    Desc,
}

impl SortDirection {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Asc => "asc",
            Self::Desc => "desc",
        }
    }

    pub const fn toggle(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }

    pub fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::Asc => I18n::t(locale, "library", "ascending"),
            Self::Desc => I18n::t(locale, "library", "descending"),
        }
    }
}

pub(super) const MATCH_TYPE_OPTIONS: &[(&str, &str)] =
    &[("", "any"), ("match", "match"), ("money", "money")];
pub(super) const RESULT_OPTIONS: &[(&str, &str)] = &[
    ("", "any"),
    ("completed", "completed"),
    ("white_won", "whiteWon"),
    ("black_won", "blackWon"),
    ("draw", "draw"),
    ("ongoing", "ongoing"),
    ("unknown", "unknown"),
];
pub(super) const SCOPED_RESULTS: &[(&str, &str)] = &[
    ("", "any"),
    ("player_won", "profileWon"),
    ("player_lost", "profileLost"),
    ("completed", "completed"),
    ("white_won", "whiteWon"),
    ("black_won", "blackWon"),
    ("draw", "draw"),
    ("ongoing", "ongoing"),
    ("unknown", "unknown"),
];
pub(super) const ANALYSIS_STATUS_OPTIONS: &[(&str, &str)] = &[
    ("", "any"),
    ("none", "noAnalysis"),
    ("completed", "completed"),
    ("imported", "importedFile"),
    ("partial", "partial"),
    ("active", "activeAnalysis"),
    ("failed", "failed"),
];
pub(super) const FORMAT_OPTIONS: &[(&str, &str)] = &[
    ("", "any"),
    ("xg", "formatXg"),
    ("sgf", "formatSgf"),
    ("mat", "formatMat"),
    ("bgf", "formatBgf"),
];

/// Parses a non-negative integer points filter value.
pub fn parse_filter_points(raw: &str) -> Option<i32> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<i32>().ok().filter(|&v| v >= 0)
}

/// Parses a non-negative finite PR filter value (accepting `.` or `,` decimals).
pub fn parse_filter_pr(raw: &str) -> Option<f64> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    t.replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.0)
}

/// Complete library search & filter criteria mapped onto [`LibraryQuery`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryFilterState {
    pub refinements: neondojo::databases::LibraryRefinements,
    pub player_id: Option<Uuid>,
    pub virtual_player_id: Option<Uuid>,
    pub q: String,
    pub player: String,
    pub match_name: String,
    pub tournament: String,
    pub round: String,
    pub place: String,
    pub date_field: String,
    pub date_from: String,
    pub date_to: String,
    pub tag: String,
    pub comment: String,
    pub match_type: String,
    pub result: String,
    pub match_points_min: String,
    pub match_points_max: String,
    pub analysis_status: String,
    pub has_warnings: Option<bool>,
    pub format: String,
    pub pr_min: String,
    pub pr_max: String,
    /// Validated 14-character GNUbg Position ID (when Position search is active).
    pub position_id: String,
}

impl Default for LibraryFilterState {
    fn default() -> Self {
        Self {
            refinements: Default::default(),
            player_id: None,
            virtual_player_id: None,
            q: String::new(),
            player: String::new(),
            match_name: String::new(),
            tournament: String::new(),
            round: String::new(),
            place: String::new(),
            date_field: "played".to_string(),
            date_from: String::new(),
            date_to: String::new(),
            tag: String::new(),
            comment: String::new(),
            match_type: String::new(),
            result: String::new(),
            match_points_min: String::new(),
            match_points_max: String::new(),
            analysis_status: String::new(),
            has_warnings: None,
            format: String::new(),
            pr_min: String::new(),
            pr_max: String::new(),
            position_id: String::new(),
        }
    }
}

fn non_empty_trimmed(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

impl LibraryFilterState {
    pub fn from_library_query(query: &LibraryQuery) -> Self {
        Self {
            refinements: query.refinements.clone(),
            player_id: query.player_id,
            virtual_player_id: query.virtual_player_id,
            q: query.q.clone().unwrap_or_default(),
            player: query.player.clone().unwrap_or_default(),
            match_name: query.match_name.clone().unwrap_or_default(),
            tournament: query.tournament.clone().unwrap_or_default(),
            round: query.round.clone().unwrap_or_default(),
            place: query.place.clone().unwrap_or_default(),
            date_field: query
                .date_field
                .clone()
                .filter(|v| v == "imported")
                .unwrap_or_else(|| "played".to_string()),
            date_from: query
                .date_from
                .map(|d| d.format("%Y-%m-%d").to_string())
                .unwrap_or_default(),
            date_to: query
                .date_to
                .map(|d| d.format("%Y-%m-%d").to_string())
                .unwrap_or_default(),
            tag: query.tag.clone().unwrap_or_default(),
            comment: query.comment.clone().unwrap_or_default(),
            match_type: query.match_type.clone().unwrap_or_default(),
            result: query.result.clone().unwrap_or_default(),
            match_points_min: query
                .match_points_min
                .map(|v| v.to_string())
                .unwrap_or_default(),
            match_points_max: query
                .match_points_max
                .map(|v| v.to_string())
                .unwrap_or_default(),
            analysis_status: query.analysis_status.clone().unwrap_or_default(),
            has_warnings: query.has_warnings,
            format: query.format.clone().unwrap_or_default(),
            pr_min: query.pr_min.map(|v| v.to_string()).unwrap_or_default(),
            pr_max: query.pr_max.map(|v| v.to_string()).unwrap_or_default(),
            position_id: query.position_id.clone().unwrap_or_default(),
        }
    }

    pub fn has_position_filter(&self) -> bool {
        is_valid_position_id(&self.position_id)
    }

    pub fn scoped(&self) -> bool {
        self.player_id.is_some() || self.virtual_player_id.is_some()
    }

    pub fn set_scope(&mut self, player: Option<Uuid>, profile: Option<Uuid>) {
        self.player_id = player;
        self.virtual_player_id = profile;
        if !self.scoped() && matches!(self.result.as_str(), "player_won" | "player_lost") {
            self.result.clear();
        }
    }

    pub fn has_active_filters(&self) -> bool {
        self.has_warnings.is_some()
            || !self.refinements.is_empty()
            || self.scoped()
            || [
                &self.q,
                &self.player,
                &self.match_name,
                &self.tournament,
                &self.round,
                &self.place,
                &self.date_from,
                &self.date_to,
                &self.tag,
                &self.comment,
                &self.match_type,
                &self.result,
                &self.match_points_min,
                &self.match_points_max,
                &self.analysis_status,
                &self.format,
                &self.pr_min,
                &self.pr_max,
                &self.position_id,
            ]
            .iter()
            .any(|v| !v.trim().is_empty())
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Returns true when a date field holds text the filter cannot read or `from > to`.
    pub fn has_invalid_date(&self) -> bool {
        let from_raw = self.date_from.trim();
        let to_raw = self.date_to.trim();
        if (!from_raw.is_empty() && parse_filter_date(from_raw).is_none())
            || (!to_raw.is_empty() && parse_filter_date(to_raw).is_none())
        {
            return true;
        }
        parse_filter_date(from_raw)
            .zip(parse_filter_date(to_raw))
            .is_some_and(|(a, b)| a > b)
    }

    /// Returns true when Min/Max points holds non-integer/negative text or `min > max`.
    pub fn has_invalid_points(&self) -> bool {
        let min_raw = self.match_points_min.trim();
        let max_raw = self.match_points_max.trim();
        if (!min_raw.is_empty() && parse_filter_points(min_raw).is_none())
            || (!max_raw.is_empty() && parse_filter_points(max_raw).is_none())
        {
            return true;
        }
        parse_filter_points(min_raw)
            .zip(parse_filter_points(max_raw))
            .is_some_and(|(a, b)| a > b)
    }

    /// Returns true when Min/Max PR holds invalid text or `min > max`.
    pub fn has_invalid_pr(&self) -> bool {
        let min_raw = self.pr_min.trim();
        let max_raw = self.pr_max.trim();
        if (!min_raw.is_empty() && parse_filter_pr(min_raw).is_none())
            || (!max_raw.is_empty() && parse_filter_pr(max_raw).is_none())
        {
            return true;
        }
        parse_filter_pr(min_raw)
            .zip(parse_filter_pr(max_raw))
            .is_some_and(|(a, b)| a > b)
    }

    /// Returns true when any inline filter input is invalid.
    pub fn has_validation_errors(&self) -> bool {
        self.has_invalid_date() || self.has_invalid_points() || self.has_invalid_pr()
    }

    /// Removes a single applied filter chip by its chip ID.
    pub fn remove_filter(&mut self, chip_id: &str) -> bool {
        match chip_id {
            "scope" => self.set_scope(None, None),
            "review" => self.refinements.review = None,
            "recent" => self.refinements.recent_days = None,
            "engine" => self.refinements.engine = None,
            "depth" => self.refinements.min_plies = None,
            "loss" => self.refinements.loss_milli = None,
            "q" => self.q.clear(),
            "player" => self.player.clear(),
            "match_name" => self.match_name.clear(),
            "tournament" => self.tournament.clear(),
            "round" => self.round.clear(),
            "place" => self.place.clear(),
            "date_from" => self.date_from.clear(),
            "date_to" => self.date_to.clear(),
            "tag" => self.tag.clear(),
            "comment" => self.comment.clear(),
            "match_type" => self.match_type.clear(),
            "result" => self.result.clear(),
            "match_points_min" => self.match_points_min.clear(),
            "match_points_max" => self.match_points_max.clear(),
            "analysis_status" => self.analysis_status.clear(),
            "has_warnings" => self.has_warnings = None,
            "format" => self.format.clear(),
            "pr_min" => self.pr_min.clear(),
            "pr_max" => self.pr_max.clear(),
            "position_id" => self.position_id.clear(),
            _ => return false,
        }
        true
    }

    /// Builds the backend [`LibraryQuery`] for the active database, sort, and 1-based page.
    pub fn to_library_query(
        &self,
        database_id: Option<Uuid>,
        sort: &str,
        direction: SortDirection,
        page: usize,
        page_size: usize,
    ) -> LibraryQuery {
        let valid_pos = non_empty_trimmed(&self.position_id).filter(|p| is_valid_position_id(p));
        let effective_sort =
            if valid_pos.is_none() && OccurrenceColumn::ALL.iter().any(|c| c.sort_key() == sort) {
                "created_at"
            } else {
                sort
            };

        let parsed_from = parse_filter_date(&self.date_from);
        let parsed_to = parse_filter_date(&self.date_to);
        let (date_from, date_to) = if parsed_from.zip(parsed_to).is_some_and(|(a, b)| a > b) {
            (None, None)
        } else {
            (parsed_from, parsed_to)
        };
        let date_field = if date_from.is_some() || date_to.is_some() {
            Some(if self.date_field == "imported" {
                "imported".to_string()
            } else {
                "played".to_string()
            })
        } else {
            None
        };
        let (match_points_min, match_points_max) = if self.has_invalid_points() {
            (None, None)
        } else {
            (
                parse_filter_points(&self.match_points_min),
                parse_filter_points(&self.match_points_max),
            )
        };
        let (pr_min, pr_max) = if self.has_invalid_pr() {
            (None, None)
        } else {
            (parse_filter_pr(&self.pr_min), parse_filter_pr(&self.pr_max))
        };

        LibraryQuery {
            comparison_match_ids: None,
            database_id,
            q: non_empty_trimmed(&self.q),
            player: non_empty_trimmed(&self.player),
            refinements: self.refinements.clone(),
            player_id: self.player_id,
            virtual_player_id: self.virtual_player_id,
            date_from,
            date_to,
            date_field,
            tag: non_empty_trimmed(&self.tag),
            comment: non_empty_trimmed(&self.comment),
            position_id: valid_pos,
            tournament: non_empty_trimmed(&self.tournament),
            round: non_empty_trimmed(&self.round),
            place: non_empty_trimmed(&self.place),
            match_name: non_empty_trimmed(&self.match_name),
            match_type: non_empty_trimmed(&self.match_type),
            result: non_empty_trimmed(&self.result),
            match_points_min,
            match_points_max,
            analysis_status: non_empty_trimmed(&self.analysis_status),
            has_warnings: self.has_warnings,
            format: non_empty_trimmed(&self.format),
            pr_min,
            pr_max,
            sort: Some(effective_sort.to_string()),
            direction: Some(direction.as_str().to_string()),
            after: None,
            page: Some(page.max(1) as i64),
            limit: Some(page_size as i64),
        }
    }

    /// Generates removable [`AppliedFilterChip`] pills for all valid active filters.
    pub fn applied_chips(&self, locale: Locale) -> Vec<AppliedFilterChip> {
        let mut chips = Vec::new();
        let date_prefix = if self.date_field == "imported" {
            I18n::t(locale, "library", "imported")
        } else {
            I18n::t(locale, "library", "played")
        };

        let mut push = |id: &'static str, label: String, value: &str| {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                chips.push(AppliedFilterChip::new(id, label).value(trimmed.to_string()));
            }
        };

        let t = |key| I18n::t(locale, "library", key);
        let r = &self.refinements;
        if let Some(id) = self.player_id.or(self.virtual_player_id) {
            push(
                "scope",
                t(if self.player_id.is_some() {
                    "exactPlayer"
                } else {
                    "exactProfile"
                })
                .into(),
                &id.to_string()[..8],
            );
        }
        if let Some(state) = r.review {
            push(
                "review",
                t("reviewQueue").into(),
                review_label(state, locale),
            );
        }
        if let Some(days) = r.recent_days {
            push("recent", t("recentDays").into(), &days.to_string());
        }
        if let Some(engine) = &r.engine {
            push("engine", t("engineFilter").into(), engine);
        }
        if let Some(depth) = r.min_plies {
            push("depth", t("minDepth").into(), &depth.to_string());
        }
        if let Some(loss) = r.loss_milli {
            push(
                "loss",
                t("minLoss").into(),
                &neondojo_i18n::format_decimal(locale, f64::from(loss) / 1000., 3, 3),
            );
        }
        push(
            "q",
            I18n::t(locale, "position-browser", "q").to_string(),
            &self.q,
        );
        push(
            "player",
            I18n::t(locale, "library", "player").to_string(),
            &self.player,
        );
        push(
            "match_name",
            I18n::t(locale, "library", "matchName").to_string(),
            &self.match_name,
        );
        push(
            "tournament",
            I18n::t(locale, "library", "tournament").to_string(),
            &self.tournament,
        );
        push(
            "round",
            I18n::t(locale, "library", "round").to_string(),
            &self.round,
        );
        push(
            "place",
            I18n::t(locale, "library", "place").to_string(),
            &self.place,
        );
        let parsed_from = parse_filter_date(&self.date_from);
        let parsed_to = parse_filter_date(&self.date_to);
        if !parsed_from.zip(parsed_to).is_some_and(|(a, b)| a > b) {
            if let Some(date) = parsed_from {
                push(
                    "date_from",
                    format!("{date_prefix} · {}", I18n::t(locale, "library", "dateFrom")),
                    &format_naive_date_medium(locale, date),
                );
            }
            if let Some(date) = parsed_to {
                push(
                    "date_to",
                    format!("{date_prefix} · {}", I18n::t(locale, "library", "dateTo")),
                    &format_naive_date_medium(locale, date),
                );
            }
        }
        push(
            "tag",
            I18n::t(locale, "library", "tag").to_string(),
            &self.tag,
        );
        push(
            "comment",
            I18n::t(locale, "library", "comment").to_string(),
            &self.comment,
        );
        for (id, label, value, options) in [
            ("match_type", "type", &self.match_type, MATCH_TYPE_OPTIONS),
            ("result", "result", &self.result, SCOPED_RESULTS),
            (
                "analysis_status",
                "analysis",
                &self.analysis_status,
                ANALYSIS_STATUS_OPTIONS,
            ),
            ("format", "format", &self.format, FORMAT_OPTIONS),
        ] {
            let value = value.trim();
            if !value.is_empty() {
                let text = options
                    .iter()
                    .find(|&&(v, _)| v == value)
                    .map_or(value, |&(_, key)| I18n::t(locale, "library", key));
                push(id, I18n::t(locale, "library", label).to_string(), text);
            }
        }
        if let Some(has_warnings) = self.has_warnings {
            let key = if has_warnings {
                "withWarnings"
            } else {
                "withoutWarnings"
            };
            push(
                "has_warnings",
                I18n::t(locale, "library", "warningsFilter").to_string(),
                I18n::t(locale, "library", key),
            );
        }
        if !self.has_invalid_points() {
            if let Some(min) = parse_filter_points(&self.match_points_min) {
                push(
                    "match_points_min",
                    I18n::t(locale, "library", "minPoints").to_string(),
                    &min.to_string(),
                );
            }
            if let Some(max) = parse_filter_points(&self.match_points_max) {
                push(
                    "match_points_max",
                    I18n::t(locale, "library", "maxPoints").to_string(),
                    &max.to_string(),
                );
            }
        }
        if !self.has_invalid_pr() {
            if let Some(min) = parse_filter_pr(&self.pr_min) {
                push(
                    "pr_min",
                    I18n::t(locale, "library", "minPr").to_string(),
                    &format_pr(Some(min), locale),
                );
            }
            if let Some(max) = parse_filter_pr(&self.pr_max) {
                push(
                    "pr_max",
                    I18n::t(locale, "library", "maxPr").to_string(),
                    &format_pr(Some(max), locale),
                );
            }
        }
        if self.has_position_filter() {
            push(
                "position_id",
                I18n::t(locale, "app", "app.positionId").to_string(),
                &self.position_id,
            );
        }

        chips
    }
}

// ── Cross-Page Deduped Selection (Cap 100 / Export Cap 50) ───────────────────

/// Summary of a batch action response, distinguishing succeeded vs retained failed IDs.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BatchActionSummary {
    pub succeeded: usize,
    pub failed: usize,
    pub status_counts: BTreeMap<String, usize>,
    errors: Vec<BatchError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BatchError {
    Known(LibraryActionErrorCode),
    Diagnostic(String),
}

impl BatchActionSummary {
    pub fn has_failures(&self) -> bool {
        self.failed > 0
    }

    pub fn format_message(&self, locale: Locale) -> String {
        let mut parts = Vec::new();
        for (status, count) in &self.status_counts {
            let label = match status.as_str() {
                "copied" => I18n::t(locale, "library", "copied"),
                "moved" => I18n::t(locale, "library", "moved"),
                "deleted" => I18n::t(locale, "library", "deleted"),
                "tagged" => I18n::t(locale, "library", "tagged"),
                "duplicate" => I18n::t(locale, "library", "duplicate"),
                "same_database" => I18n::t(locale, "library", "sameDatabase"),
                "not_found" => I18n::t(locale, "library", "notFound"),
                "busy" => I18n::t(locale, "library", "busy"),
                "skipped" => I18n::t(locale, "library", "skipped"),
                _ => I18n::t(locale, "library", "error"),
            };
            parts.push(format!("{label}: {count}"));
        }
        if !self.errors.is_empty() {
            let details = self
                .errors
                .iter()
                .map(|error| match error {
                    BatchError::Known(LibraryActionErrorCode::TooManyTags) => {
                        I18n::t(locale, "library", "tooManyMatchTags")
                    }
                    BatchError::Known(LibraryActionErrorCode::PausedMatch) => {
                        I18n::t(locale, "library", "resumePausedMatch")
                    }
                    BatchError::Known(LibraryActionErrorCode::EngineDuelMatch) => {
                        I18n::t(locale, "library", "engineDuelCannotMoveOrCopy")
                    }
                    BatchError::Known(LibraryActionErrorCode::RunningCompetitionMatch) => {
                        I18n::t(locale, "library", "completeCompetitionBeforeCopy")
                    }
                    BatchError::Known(LibraryActionErrorCode::ActionFailed) => {
                        I18n::t(locale, "library", "actionFailed")
                    }
                    BatchError::Diagnostic(message) => message.as_str(),
                })
                .collect::<Vec<_>>();
            parts.push(details.join("; "));
        }
        parts.join(" · ")
    }
}

/// Identifies a batch target and retains the details shown before deletion.
pub(super) struct BatchMatch {
    pub id: Uuid,
    pub filename: SharedString,
    match_no: i64,
    database: String,
    imported_at: DateTime<Utc>,
}

impl BatchMatch {
    pub fn details(&self, locale: Locale) -> String {
        I18n::format(
            locale,
            "library",
            "deleteMatchDetails",
            &[
                ("id", Param::from(self.match_no.to_string())),
                ("database", Param::from(self.database.as_str())),
                (
                    "date",
                    Param::from(format_datetime_medium_local(locale, self.imported_at)),
                ),
            ],
        )
    }
}

/// Cross-page deduplicated match selection enforcing the 100-match cap,
/// 50-match export cap, paused-match restrictions, and partial-failure retention.
#[derive(Debug, Default)]
pub struct LibrarySelectionState {
    items: Vec<DatabaseMatch>,
}

impl LibrarySelectionState {
    /// A review-only edit increments the metadata version, including off-page rows.
    pub(super) fn reviewed(&mut self, ids: &[Uuid], state: neondojo::databases::ReviewState) {
        for m in &mut self.items {
            if ids.contains(&m.id) {
                m.review_state = state;
                m.version += 1;
            }
        }
    }

    pub fn items(&self) -> &[DatabaseMatch] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn is_at_cap(&self) -> bool {
        self.items.len() >= MAX_SELECTION
    }

    pub fn contains(&self, id: Uuid) -> bool {
        self.items.iter().any(|m| m.id == id)
    }

    pub(super) fn batch_matches(&self, databases: &[Database], locale: Locale) -> Vec<BatchMatch> {
        self.items
            .iter()
            .map(|m| {
                let database = databases
                    .iter()
                    .find(|db| db.id == m.database_id)
                    .map(|db| database_display_name(db, locale))
                    .or_else(|| m.occurrence.as_ref().map(|o| o.database_name.clone()))
                    .unwrap_or_else(|| m.database_id.to_string());
                BatchMatch {
                    id: m.id,
                    filename: m.filename.clone().into(),
                    match_no: m.match_no,
                    database,
                    imported_at: m.created_at,
                }
            })
            .collect()
    }

    pub fn single(&self) -> Option<&DatabaseMatch> {
        if self.items.len() == 1 {
            self.items.first()
        } else {
            None
        }
    }

    pub fn has_paused(&self) -> bool {
        self.items.iter().any(|m| m.play_paused)
    }

    pub fn has_engine_duel(&self) -> bool {
        self.items
            .iter()
            .any(|m| m.database_id == ENGINE_DUELS_DATABASE_ID)
    }

    /// True when the current selection is non-empty and within the 50-match export cap.
    pub fn can_export(&self) -> bool {
        !self.items.is_empty() && self.items.len() <= MAX_EXPORT_SELECTION
    }

    /// True when delete is permitted for the current selection (Engine Duels may be deleted).
    pub fn can_delete(&self) -> bool {
        !self.items.is_empty() && !self.has_paused()
    }

    /// True when copy/move are permitted for the current selection (excludes Paused & Engine Duels).
    pub fn can_mutate_membership(&self) -> bool {
        self.can_delete() && !self.has_engine_duel()
    }

    /// True when the selection may be copied. A Competition match still being
    /// played stays out: its copy would have no session to keep it from
    /// analysis and the performance rating.
    pub fn can_copy(&self) -> bool {
        self.can_mutate_membership() && !self.items.iter().any(is_unfinished_competition)
    }

    /// Returns `(analyzable_matches, unavailable_count)` for the current selection.
    pub fn partition_analyzable(&self) -> (Vec<DatabaseMatch>, usize) {
        let analyzable: Vec<DatabaseMatch> = self
            .items
            .iter()
            .filter(|m| can_analyze_match(m))
            .map(clone_database_match)
            .collect();
        let unavailable = self.items.len().saturating_sub(analyzable.len());
        (analyzable, unavailable)
    }

    /// Adds or removes matches while deduplicating by `match.id` and capping at [`MAX_SELECTION`].
    pub fn set_many(&mut self, matches: &[DatabaseMatch], checked: bool) {
        if checked {
            for m in matches {
                if let Some(existing) = self.items.iter_mut().find(|x| x.id == m.id) {
                    *existing = clone_database_match(m);
                } else if self.items.len() < MAX_SELECTION {
                    self.items.push(clone_database_match(m));
                }
            }
        } else {
            let remove_ids: BTreeSet<Uuid> = matches.iter().map(|m| m.id).collect();
            self.items.retain(|m| !remove_ids.contains(&m.id));
        }
    }

    /// Refreshes cached match metadata for selected items that appear in the latest page.
    pub fn sync_visible_page(&mut self, page_items: &[DatabaseMatch]) {
        for selected in &mut self.items {
            if let Some(fresh) = page_items.iter().find(|m| m.id == selected.id) {
                *selected = clone_database_match(fresh);
            }
        }
    }

    /// Selects a contiguous inclusive range of rows on the current page (`Shift+click`).
    pub fn select_range(&mut self, rows: &[DatabaseMatch], anchor: usize, target: usize) {
        if rows.is_empty() {
            return;
        }
        let start = anchor.min(target).min(rows.len() - 1);
        let end = anchor.max(target).min(rows.len() - 1);
        self.set_many(&rows[start..=end], true);
    }

    /// Selects every duplicate copy except the oldest entry (index 0) in each listed group,
    /// respecting the 100-match cap. Returns how many matches were added.
    pub fn select_duplicate_copies(&mut self, groups: &[DuplicateMatchGroup]) -> usize {
        let before = self.items.len();
        for group in groups {
            for copy in group.items.iter().skip(1) {
                if self.items.len() >= MAX_SELECTION {
                    break;
                }
                if !self.contains(copy.id) {
                    self.items.push(clone_database_match(copy));
                }
            }
            if self.items.len() >= MAX_SELECTION {
                break;
            }
        }
        self.items.len().saturating_sub(before)
    }

    pub(super) fn best_copy_index(group: &DuplicateMatchGroup) -> usize {
        group
            .items
            .iter()
            .enumerate()
            .max_by_key(|(idx, m)| {
                let analysis_rank: u8 = match m.analysis_status.as_deref() {
                    Some("completed") => 4,
                    Some("imported") => 3,
                    Some("partial") => 2,
                    Some("running" | "queued") => 1,
                    _ => 0,
                };
                let annotated_rank: u8 =
                    u8::from(!m.tags.is_empty() || !m.comment.trim().is_empty());
                let no_warnings: u8 = u8::from(m.import_warning_count == 0);
                // Prefer highest analysis rank, then annotated, then zero warnings,
                // then oldest entry (lowest index).
                (
                    analysis_rank,
                    annotated_rank,
                    no_warnings,
                    std::cmp::Reverse(*idx),
                )
            })
            .map(|(idx, _)| idx)
            .unwrap_or(0)
    }

    /// Keep unrelated matches out of a duplicate cleanup.
    pub fn select_duplicate_copies_smart(&mut self, groups: &[DuplicateMatchGroup]) -> usize {
        self.clear();
        for group in groups {
            if group.items.len() <= 1 {
                continue;
            }
            let keep_idx = Self::best_copy_index(group);
            for (idx, copy) in group.items.iter().enumerate() {
                if idx == keep_idx {
                    continue;
                }
                if self.items.len() >= MAX_SELECTION {
                    break;
                }
                if !self.contains(copy.id) {
                    self.items.push(clone_database_match(copy));
                }
            }
            if self.items.len() >= MAX_SELECTION {
                break;
            }
        }
        self.items.len()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Evaluates a backend [`ActionResponse`], keeping ONLY failed match IDs selected
    /// (partial batch failure retention) and returning a structured summary.
    pub fn retain_failed(&mut self, response: &ActionResponse) -> BatchActionSummary {
        let mut summary = BatchActionSummary::default();
        let mut failed_ids = BTreeSet::new();

        for item in &response.results {
            *summary
                .status_counts
                .entry(item.status.clone())
                .or_insert(0) += 1;
            if SUCCEEDED_ACTION_STATUSES.contains(&item.status.as_str()) {
                summary.succeeded += 1;
            } else {
                summary.failed += 1;
                failed_ids.insert(item.match_id);
                let error = item.error_code.map(BatchError::Known).or_else(|| {
                    item.error
                        .as_ref()
                        .filter(|s| !s.trim().is_empty())
                        .cloned()
                        .map(BatchError::Diagnostic)
                });
                if let Some(error) = error
                    && !summary.errors.contains(&error)
                {
                    summary.errors.push(error);
                }
            }
        }

        if failed_ids.is_empty() {
            self.items.clear();
        } else {
            self.items.retain(|m| failed_ids.contains(&m.id));
        }
        summary
    }
}

// ── Bulk Analysis Progress Tracking ──────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
struct TrackedBulkJob {
    database_id: Option<Uuid>,
    job: LibraryBulkJobStatus,
}

impl TrackedBulkJob {
    fn is_terminal(&self) -> bool {
        matches!(self.job.status.as_str(), "completed" | "failed" | "missing")
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct BulkAnalysisProgress {
    pub total: usize,
    pub completed: usize,
    pub failed: usize,
    pub missing: usize,
    pub loading: bool,
}

/// Tracks bulk-analysis jobs across refreshes and persists the accepted IDs
/// in `LocalUiState::library.bulk_analysis_jobs`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BulkAnalysisTracker {
    jobs: BTreeMap<Uuid, TrackedBulkJob>,
    match_jobs: BTreeSet<(Uuid, Uuid)>,
    match_labels: BTreeMap<Uuid, String>,
}

impl BulkAnalysisTracker {
    pub fn from_prefs(prefs: &LibraryUiPrefs) -> Self {
        let mut jobs = BTreeMap::new();
        for (&job_id, &database_id) in &prefs.bulk_analysis_jobs {
            jobs.insert(
                job_id,
                TrackedBulkJob {
                    database_id,
                    job: LibraryBulkJobStatus {
                        id: job_id,
                        match_id: None,
                        status: "loading".into(),
                        progress: 0,
                        completed_games: 0,
                        total_games: 0,
                        error: None,
                    },
                },
            );
        }
        Self {
            jobs,
            match_jobs: BTreeSet::new(),
            match_labels: BTreeMap::new(),
        }
    }

    pub fn write_to_prefs(&self, prefs: &mut LibraryUiPrefs) {
        prefs.bulk_analysis_jobs = self
            .jobs
            .values()
            .map(|j| (j.job.id, j.database_id))
            .collect();
    }

    pub fn remember_match_label(&mut self, match_id: Uuid, label: String) {
        self.match_labels.insert(match_id, label);
    }

    pub fn match_label(&self, match_id: Uuid) -> Option<&str> {
        self.match_labels.get(&match_id).map(String::as_str)
    }

    pub fn track_jobs(&mut self, submitted: &[(Job, Uuid)], continues_batch: bool) {
        if !continues_batch && !self.has_active_jobs() {
            self.jobs.clear();
            self.match_jobs.clear();
        }
        for (job, database_id) in submitted {
            if let Some(match_id) = job.match_uuid {
                self.match_jobs.insert((match_id, job.id));
            }
            self.jobs.insert(
                job.id,
                TrackedBulkJob {
                    database_id: Some(*database_id),
                    job: job.into(),
                },
            );
        }
    }

    pub fn jobs_in_scope(&self, database_id: Option<Uuid>) -> Vec<&LibraryBulkJobStatus> {
        self.jobs
            .values()
            .filter(|j| database_id.is_none() || j.database_id == database_id)
            .map(|j| &j.job)
            .collect()
    }

    pub fn active_jobs_in_scope(&self, database_id: Option<Uuid>) -> Vec<Uuid> {
        self.jobs
            .values()
            .filter(|j| !j.is_terminal() && (database_id.is_none() || j.database_id == database_id))
            .map(|j| j.job.id)
            .collect()
    }

    pub fn failed_match_ids(&self, database_id: Option<Uuid>) -> Vec<Uuid> {
        self.jobs
            .values()
            .filter(|j| {
                j.job.status == "failed" && (database_id.is_none() || j.database_id == database_id)
            })
            .filter_map(|j| j.job.match_id)
            .collect()
    }

    pub fn apply_single(&mut self, job: LibraryBulkJobStatus) {
        if let Some(tracked) = self.jobs.get_mut(&job.id) {
            let match_id = job.match_id.or(tracked.job.match_id);
            let mut next = job;
            next.match_id = match_id;
            if let Some(mid) = match_id {
                self.match_jobs.insert((mid, next.id));
            }
            tracked.job = next;
        }
    }

    pub fn jobs_for_match(&self, match_id: Uuid) -> impl Iterator<Item = &LibraryBulkJobStatus> {
        self.match_jobs
            .range((match_id, Uuid::nil())..=(match_id, Uuid::max()))
            .map(|(_, job_id)| &self.jobs[job_id].job)
    }

    pub fn active_job_ids(&self) -> Vec<Uuid> {
        self.jobs
            .values()
            .filter(|j| !j.is_terminal())
            .map(|j| j.job.id)
            .collect()
    }

    pub fn has_active_jobs(&self) -> bool {
        self.jobs.values().any(|j| !j.is_terminal())
    }

    /// Apply committed progress for this batch and report whether a job finished.
    pub fn apply_batch(&mut self, statuses: Vec<LibraryBulkJobStatus>) -> (bool, bool) {
        let mut changed = false;
        let mut finished = false;
        for mut job in statuses {
            if let Some(tracked) = self.jobs.get_mut(&job.id)
                && !tracked.is_terminal()
                && tracked.job != job
            {
                job.match_id = job.match_id.or(tracked.job.match_id);
                if let Some(match_id) = job.match_id {
                    self.match_jobs.insert((match_id, job.id));
                }
                tracked.job = job;
                changed = true;
                finished |= tracked.is_terminal();
            }
        }
        (changed, finished)
    }

    pub fn scope_progress(&self, database_id: Option<Uuid>) -> Option<BulkAnalysisProgress> {
        let mut progress = BulkAnalysisProgress::default();
        for job in self
            .jobs
            .values()
            .filter(|j| database_id.is_none() || j.database_id == database_id)
        {
            progress.total += 1;
            match job.job.status.as_str() {
                "completed" => progress.completed += 1,
                "failed" => progress.failed += 1,
                "missing" => progress.missing += 1,
                "loading" => progress.loading = true,
                _ => {}
            }
        }
        (progress.total != 0).then_some(progress)
    }

    pub fn dismiss_if_finished(&mut self) {
        if !self.has_active_jobs() {
            self.jobs.clear();
            self.match_jobs.clear();
        }
    }
}

// ── Notes Search & Duplicate Finder States ───────────────────────────────────

#[derive(Debug, Default, Clone)]
pub struct NotesSearchState {
    pub query: String,
    pub exact_tag: String,
    pub kind: Option<AnnotationKind>,
    pub page: usize,
    pub loading: bool,
    pub searched: bool,
    pub error: Option<String>,
    pub hits: Vec<AnnotationHit>,
    pub total: Option<i64>,
}

impl NotesSearchState {
    pub fn new() -> Self {
        Self {
            page: 1,
            ..Self::default()
        }
    }

    /// Validates annotation search input before hitting the backend (3–200 chars or exact tag).
    pub fn validate(&self, locale: Locale) -> Result<(), String> {
        let q = self.query.trim();
        let tag = self.exact_tag.trim();
        if q.is_empty() && tag.is_empty() {
            return Err(I18n::t(locale, "annotation", "searchRequired").to_string());
        }
        if !q.is_empty() {
            let char_len = q.chars().count();
            if char_len < 3 {
                return Err(I18n::t(locale, "annotation", "queryTooShort").to_string());
            }
            if char_len > 200 {
                return Err(I18n::t(locale, "annotation", "queryTooLong").to_string());
            }
            if q.chars().any(|c| c.is_control()) {
                return Err(I18n::t(locale, "annotation", "invalidQuery").to_string());
            }
        }
        if tag.chars().any(|c| c.is_control()) {
            return Err(I18n::t(locale, "annotation", "invalidTag").to_string());
        }
        Ok(())
    }

    pub fn to_query(&self, database_id: Option<Uuid>) -> AnnotationSearchQuery {
        AnnotationSearchQuery {
            q: non_empty_trimmed(&self.query),
            tag: non_empty_trimmed(&self.exact_tag),
            kind: self.kind,
            after: None,
            page: Some(self.page.max(1) as i64),
            limit: Some(NOTES_PAGE_SIZE as i64),
            database_id,
        }
    }
}

#[derive(Debug, Default)]
pub struct DuplicateFinderState {
    pub groups: Vec<DuplicateMatchGroup>,
    pub next_cursor: Option<String>,
    pub total_groups: i64,
    pub total_matches: i64,
    pub loading: bool,
    pub loading_more: bool,
    pub searched: bool,
    pub error: Option<String>,
}

impl DuplicateFinderState {
    pub fn clear(&mut self) {
        self.groups.clear();
        self.next_cursor = None;
        self.total_groups = 0;
        self.total_matches = 0;
        self.searched = false;
        self.error = None;
    }
}

// ── Native Import Run State ──────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportFileStatus {
    Imported {
        match_id: Uuid,
        position_count: i32,
        warnings: Vec<ImportWarning>,
    },
    Duplicate {
        match_id: Uuid,
        warnings: Vec<ImportWarning>,
    },
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct ImportFileRow {
    pub path: PathBuf,
    pub display_name: String,
    pub status: ImportFileStatus,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ImportRowFilter {
    #[default]
    All,
    Failed,
    Warnings,
    Duplicates,
}

#[derive(Debug, Clone)]
pub struct ImportRunState {
    pub open_single_match: bool,
    pub running: bool,
    pub stopping: bool,
    pub stopped: bool,
    pub total: usize,
    pub done: usize,
    pub imported: usize,
    pub duplicates: usize,
    pub failed: usize,
    pub skipped_unsupported: usize,
    pub ignored_hidden: usize,
    pub destination_name: SharedString,
    pub rows: Vec<ImportFileRow>,
    pub filter: ImportRowFilter,
    pub error: Option<String>,
    pub cancel_flag: Arc<AtomicBool>,
}

impl ImportRunState {
    pub fn start(
        total: usize,
        skipped_unsupported: usize,
        ignored_hidden: usize,
        destination_name: impl Into<SharedString>,
    ) -> Self {
        Self {
            open_single_match: false,
            running: total > 0,
            stopping: false,
            stopped: false,
            total,
            done: 0,
            imported: 0,
            duplicates: 0,
            failed: 0,
            skipped_unsupported,
            ignored_hidden,
            destination_name: destination_name.into(),
            rows: Vec::with_capacity(total.min(256)),
            filter: ImportRowFilter::All,
            error: None,
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn imported_match_ids(&self) -> Vec<Uuid> {
        self.rows
            .iter()
            .filter_map(|r| match r.status {
                ImportFileStatus::Imported { match_id, .. } => Some(match_id),
                _ => None,
            })
            .collect()
    }

    pub fn rows_with_warnings_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| match &r.status {
                ImportFileStatus::Imported { warnings, .. }
                | ImportFileStatus::Duplicate { warnings, .. } => !warnings.is_empty(),
                ImportFileStatus::Failed(_) => false,
            })
            .count()
    }

    pub fn filtered_row_indices(&self) -> Vec<usize> {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, r)| match self.filter {
                ImportRowFilter::All => true,
                ImportRowFilter::Failed => matches!(r.status, ImportFileStatus::Failed(_)),
                ImportRowFilter::Warnings => match &r.status {
                    ImportFileStatus::Imported { warnings, .. }
                    | ImportFileStatus::Duplicate { warnings, .. } => !warnings.is_empty(),
                    ImportFileStatus::Failed(_) => false,
                },
                ImportRowFilter::Duplicates => {
                    matches!(r.status, ImportFileStatus::Duplicate { .. })
                }
            })
            .map(|(idx, _)| idx)
            .collect()
    }

    pub fn request_stop(&mut self) {
        if self.running {
            self.stopping = true;
            self.cancel_flag.store(true, Ordering::SeqCst);
        }
    }

    pub fn record_row(&mut self, row: ImportFileRow) {
        self.done += 1;
        match &row.status {
            ImportFileStatus::Imported { .. } => self.imported += 1,
            ImportFileStatus::Duplicate { .. } => self.duplicates += 1,
            ImportFileStatus::Failed(_) => self.failed += 1,
        }
        self.rows.push(row);
    }

    /// Match to open after this batch, provided the user still wants the result.
    pub fn completed_match_to_open(&self) -> Option<Uuid> {
        if !self.open_single_match
            || self.running
            || self.stopped
            || self.cancel_flag.load(Ordering::SeqCst)
        {
            return None;
        }
        let [row] = self.rows.as_slice() else {
            return None;
        };
        match row.status {
            ImportFileStatus::Imported { match_id, .. }
            | ImportFileStatus::Duplicate { match_id, .. } => Some(match_id),
            ImportFileStatus::Failed(_) => None,
        }
    }

    pub fn finish(&mut self, was_stopped: bool) {
        self.running = false;
        self.stopping = false;
        self.stopped = was_stopped;
    }

    pub fn total_warning_count(&self) -> usize {
        self.rows
            .iter()
            .map(|r| match &r.status {
                ImportFileStatus::Imported { warnings, .. }
                | ImportFileStatus::Duplicate { warnings, .. } => warnings.len(),
                ImportFileStatus::Failed(_) => 0,
            })
            .sum()
    }
}
