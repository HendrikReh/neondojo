//! All Analyzed Decisions sub-view.
//!
//! Features:
//! - Auto-searches once on first visit for `My player profile` (or all players when blank)
//! - Lossless `Insights -> Decision Search` preset handoff preserving all 12 preset fields
//! - Compact 2-row filter bar + removable `AppliedFilterChips` + coupled Kind/Error radios
//!   + quick loss chips + expandable `More filters` (Theme, Coach's note, Score situation,
//!     Cube stage, Period, Crawford, Independent only, Database, Game plan, Away, Cube)
//! - Named Saved Decision Searches persisted in `position_filters` (`scope = "decisions"`)
//! - Viewport-filling flex `DataTable` with multi-select (up to 200), keyboard nav
//!   (`↑`/`↓`/`j`/`k`/`Home`/`End`/`Space`/`Enter`), double-click to open in Analysis,
//!   compact columns, and persisted column visibility
//! - Resizable right-hand preview pane (`PreviewSplitterState`) with interactive
//!   `Best | Played` + `Initial | Arrows | Final` board preview, `Game plan` / `Theme` /
//!   `Coach's note` pills, `MoveExplanationView`, and cross-actions (`Open in Analysis`,
//!   `Bookmark`, `Add to deck`, `Find similar`, `Edit position`)

use super::columns::{DecisionTableColumn, DecisionTableLayout, POSITION_SELECTION_LIMIT};
use super::decision_dialogs::{DecisionDeckDialogView, DecisionPracticeDialogView};
use super::decision_grid::{DecisionGrid, DecisionSearchTableHost};
use super::practice_board::position_to_board_position;
use super::{
    ALL_GAME_PLANS, ALL_MISTAKE_KINDS, PreviewSplitterState, checker_theme_label, coach_note_label,
    cube_stage_label, game_plan_label, mistake_kind_label, period_label, save_positions_pref,
    score_situation_label, spawn_facade_read, spawn_facade_write,
};
use crate::app_context::{DesktopAppContext, themed_board};
use crate::events::{DecisionSearchPreset, WorkspaceEvent, open_player_by_name};
use crate::i18n::{current_locale, format_domain_error, format_task_interruption};
use crate::local_state::LocalUiState;
use crate::review::cube_details::format_cube_context_line;
use crate::review::move_explanation::{MoveExplanationView, explain_checker_plays};
use crate::review::preview_controls::PreviewBoardControls;
use crate::review::severity::SeverityStyle;
use crate::shell::{AppNotice, AppNoticeText};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, EmptyState, StatusBanner};
use crate::ui::choice::ChoiceGroup;
use crate::ui::decimal_input::{DecimalInput, DecimalInputConfig};
use crate::ui::filter_chips::{AppliedFilterChip, AppliedFilterChips};
use crate::ui::filter_radios;
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{ModalBusyLock, open_library_dialog};
use crate::ui::pagination::{
    NumberedSearchPagination, rows_per_page, save_page_size, saved_page_size,
};
use crate::workspaces::library::state::database_display_name;
use crate::workspaces::scope_picker::{PlayerPicker, database_scope_picker};
use chrono::{Duration, Local};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription,
    TestSupportExt, Window,
    base::StyledExt,
    component::input::{Input, InputEvent, InputState},
    component::{Disableable, checkbox::Checkbox},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::checker_themes::{CheckerTheme, CoachNote};
use neondojo::configuration::ErrorThresholds;
use neondojo::databases::Database;
use neondojo::facade::BackendFacade;
use neondojo::game_plan::GamePlan;
use neondojo::model::Position;
use neondojo::player_insights::ScoreSituation;
use neondojo::position_browser::{
    CreateDecisionSearch, DecisionFilterDefinition, SavedDecisionSearch, UpdateDecisionSearch,
};
use neondojo::recurring_mistakes::{
    CubeOwnerFilter, CubeStage, DecisionKind, DecisionSearchPage, DecisionSearchQuery,
    LossDirection, MistakeKind, MistakeReference, MistakesQuery,
};
use neondojo_board::{BoardView, BoardViewMode};
use neondojo_i18n::{I18n, Locale, Param, format_decimal, format_int, localize_decision};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use uuid::Uuid;

pub const MAX_PRACTICE_ERRORS: usize = 20;

/// Positions-internal events emitted by [`DecisionSearchView`].
#[derive(Debug, Clone)]
pub enum DecisionSearchEvent {
    FindSimilar {
        position: Position,
        match_name: String,
    },
}

/// Typed deserialization of `DecisionSearchPage::items` entries (`DecisionHit` with
/// flattened `MistakePracticeQuestion` plus projected `theme`, `theme_notes`, `played_on`).
#[derive(Debug, Clone, Deserialize)]
pub struct DecisionHitRow {
    pub reference: MistakeReference,
    /// `"checker"`, `"cube_offer"`, or `"cube_response"`.
    pub kind: String,
    pub position: Position,
    pub players: [String; 2],
    pub engine: String,
    pub plies: Option<i32>,
    #[serde(default)]
    pub depth: Option<String>,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    pub game_plan: GamePlan,
    pub mistake_kind: Option<MistakeKind>,
    pub played: String,
    pub best: String,
    pub equity_loss: f64,
    pub match_length: i32,
    pub away: Option<[i32; 2]>,
    pub crawford: bool,
    pub cube_value: i32,
    pub cube_owner: Option<i32>,
    pub practicable: bool,
    #[serde(default)]
    pub theme: Option<CheckerTheme>,
    #[serde(default)]
    pub theme_notes: Vec<CoachNote>,
    #[serde(default)]
    pub played_on: Option<String>,
}

impl DecisionHitRow {
    /// True when this decision has a stored checker `position.id` (non-nil UUID).
    pub fn has_position(&self) -> bool {
        self.position.id != Uuid::nil()
    }

    /// True when this decision can be opened in Analysis (either checker or cube).
    pub fn is_openable(&self) -> bool {
        self.has_position() || self.position.match_uuid != Uuid::nil()
    }

    /// Builds the exact [`WorkspaceEvent::OpenMatchInAnalysis`] for either a checker
    /// decision (`position_id: Some(...)`) or a cube decision (`decision_no: Some(...)`).
    pub fn to_open_analysis_event(&self) -> Option<WorkspaceEvent> {
        if !self.is_openable() {
            return None;
        }
        if self.kind == "checker" && self.has_position() {
            Some(WorkspaceEvent::OpenMatchInAnalysis {
                match_id: self.position.match_uuid,
                game_no: Some(self.reference.game_no),
                position_id: Some(self.position.id),
                decision_no: None,
            })
        } else {
            Some(WorkspaceEvent::OpenMatchInAnalysis {
                match_id: self.position.match_uuid,
                game_no: Some(self.reference.game_no),
                position_id: None,
                decision_no: Some(self.reference.decision_no),
            })
        }
    }

    /// Stable reference key uniquely identifying a hit within a result page.
    pub fn ref_key(&self) -> String {
        let src = self
            .reference
            .job_id
            .map(|id| format!("j:{id}"))
            .or_else(|| {
                self.reference
                    .imported_analysis_id
                    .map(|id| format!("i:{id}"))
            })
            .unwrap_or_else(|| "none".into());
        format!(
            "{}:{}:{}",
            src, self.reference.game_no, self.reference.decision_no
        )
    }

    /// Returns `(theme, notes)` from SQLite projection, falling back to synchronous
    /// in-process classification for checker errors whose projection is absent.
    pub fn resolved_theme_and_notes(&self) -> (Option<CheckerTheme>, Vec<CoachNote>) {
        if self.theme.is_some() || !self.theme_notes.is_empty() {
            return (self.theme, self.theme_notes.clone());
        }
        if self.kind == "checker"
            && self.best != self.played
            && self.position.board.len() == 26
            && self.position.dice.len() >= 2
        {
            let mut board = [0i32; 26];
            board.copy_from_slice(&self.position.board);
            if let Some(c) = neondojo::checker_themes::classify(
                &board,
                self.position.player,
                [self.position.dice[0], self.position.dice[1]],
                &self.best,
                &self.played,
            ) {
                return (Some(c.theme), CoachNote::from_bits(c.notes));
            }
        }
        (None, Vec::new())
    }
}

/// Checks whether a [`DecisionKind`] and [`MistakeKind`] are mutually compatible.
pub(crate) fn kind_matches_mistake(kind: DecisionKind, mistake: MistakeKind) -> bool {
    match kind {
        DecisionKind::Checker => mistake == MistakeKind::Checker,
        DecisionKind::CubeOffer => matches!(
            mistake,
            MistakeKind::MissedDouble
                | MistakeKind::PrematureDouble
                | MistakeKind::UnclassifiedCube
        ),
        DecisionKind::CubeResponse => matches!(
            mistake,
            MistakeKind::WrongTake | MistakeKind::WrongPass | MistakeKind::UnclassifiedCube
        ),
    }
}

/// Resolves a relative period key (`"month"`, `"quarter"`, `"year"`) to an inclusive start date.
pub(crate) fn period_to_played_from(period: Option<&str>) -> Option<chrono::NaiveDate> {
    let days = match period? {
        "month" => 30,
        "quarter" => 90,
        "year" => 365,
        _ => return None,
    };
    Some(Local::now().date_naive() - Duration::days(days))
}

/// Filter draft for All Analyzed Decisions.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DecisionFilterDraft {
    pub report: Option<neondojo::player_insights::PlayerStatsQuery>,
    pub player: String,
    pub database_id: Option<Uuid>,
    pub kind: Option<DecisionKind>,
    pub mistake_kind: Option<MistakeKind>,
    pub game_plan: Option<GamePlan>,
    pub theme: Option<CheckerTheme>,
    pub coach_note: Option<CoachNote>,
    pub score_situation: Option<ScoreSituation>,
    pub cube_stage: Option<CubeStage>,
    pub crawford: Option<bool>,
    pub independent_only: bool,
    /// Relative period key (`"month"`, `"quarter"`, `"year"`), or `None` for all time.
    pub period: Option<String>,
    /// `None` inherits the profile's Error threshold (`error_thresholds.error`).
    pub min_loss: Option<String>,
    pub max_loss: String,
    pub away: String,
    pub opponent_away: String,
    pub cube_value: Option<i32>,
    pub cube_owner: Option<CubeOwnerFilter>,
}

impl DecisionFilterDraft {
    pub fn from_saved(def: &DecisionFilterDefinition) -> Self {
        let q = &def.query;
        Self {
            report: q.report,
            player: q.player.clone().unwrap_or_default(),
            database_id: q.database_id,
            kind: q.kind,
            mistake_kind: q.mistake_kind,
            game_plan: q.game_plan,
            theme: q.theme,
            coach_note: q.coach_note,
            score_situation: q.score_situation,
            cube_stage: q.cube_stage,
            crawford: q.crawford,
            independent_only: q.independent_only.unwrap_or(false),
            period: def.period.clone(),
            // An absent query bound means unrestricted. Draft None inherits the profile.
            min_loss: Some(q.min_loss.map(|v| v.to_string()).unwrap_or_default()),
            max_loss: q.max_loss.map(|v| v.to_string()).unwrap_or_default(),
            away: q.away.map(|v| v.to_string()).unwrap_or_default(),
            opponent_away: q.opponent_away.map(|v| v.to_string()).unwrap_or_default(),
            cube_value: q.cube_value,
            cube_owner: q.cube_owner,
        }
    }

    pub fn to_saved_definition(
        &self,
        profile_error_loss: f64,
        direction: LossDirection,
    ) -> Option<DecisionFilterDefinition> {
        let mut query = self.to_query(profile_error_loss, direction, 1, 50)?;
        // Relative periods resolve dynamically on execution; don't freeze played_from when period is set.
        if self.period.is_some() {
            query.played_from = None;
        }
        query.page = None;
        query.limit = None;
        Some(DecisionFilterDefinition::from_query(
            query,
            self.period.clone(),
        ))
    }

    pub fn to_query(
        &self,
        profile_error_loss: f64,
        direction: LossDirection,
        page: usize,
        page_size: usize,
    ) -> Option<DecisionSearchQuery> {
        let parse_opt_f64 = |raw: &str| -> Result<Option<f64>, ()> {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let v = neondojo_i18n::canonical_decimal(trimmed)
                .parse::<f64>()
                .map_err(|_| ())?;
            if !v.is_finite() || !(0.0..=1000.0).contains(&v) {
                return Err(());
            }
            Ok(Some(v))
        };
        let parse_opt_away = |raw: &str| -> Result<Option<i32>, ()> {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let v = trimmed.parse::<i32>().map_err(|_| ())?;
            if !(1..=64).contains(&v) {
                return Err(());
            }
            Ok(Some(v))
        };

        let min_loss = match &self.min_loss {
            None => Some(profile_error_loss),
            Some(s) => parse_opt_f64(s).ok()?,
        };
        let max_loss = parse_opt_f64(&self.max_loss).ok()?;
        if let (Some(lo), Some(hi)) = (min_loss, max_loss)
            && hi < lo
        {
            return None;
        }
        let away = parse_opt_away(&self.away).ok()?;
        let opponent_away = parse_opt_away(&self.opponent_away).ok()?;
        let trimmed_player = self.player.trim();
        let player = (!trimmed_player.is_empty()).then(|| trimmed_player.to_owned());
        // The player report measures a calendar year, including a leap day.
        let played_from = if self.report.is_some() && self.period.as_deref() == Some("year") {
            Local::now()
                .date_naive()
                .checked_sub_months(chrono::Months::new(12))
        } else {
            period_to_played_from(self.period.as_deref())
        };

        Some(DecisionSearchQuery {
            report: self.report.map(|mut scope| {
                scope.database_id = self.database_id;
                scope.since = played_from;
                scope.independent_only = self.independent_only;
                scope
            }),
            player,
            database_id: self.database_id,
            kind: self.kind,
            mistake_kind: self.mistake_kind,
            game_plan: self.game_plan,
            min_loss,
            max_loss,
            away,
            opponent_away,
            cube_value: self.cube_value,
            cube_owner: self.cube_owner,
            direction: Some(direction),
            page: Some(page.max(1)),
            limit: Some(page_size),
            theme: self.theme,
            coach_note: self.coach_note,
            score_situation: self.score_situation,
            played_from,
            played_to: None,
            independent_only: self.independent_only.then_some(true),
            crawford: self.crawford,
            cube_stage: self.cube_stage,
        })
    }

    /// Count of active filters located inside the collapsible `More filters` panel.
    pub fn active_more_filter_count(&self) -> usize {
        let mut count = 0;
        if self.database_id.is_some() {
            count += 1;
        }
        if self.game_plan.is_some() {
            count += 1;
        }
        if self.theme.is_some() {
            count += 1;
        }
        if self.coach_note.is_some() {
            count += 1;
        }
        if self.score_situation.is_some() {
            count += 1;
        }
        if self.cube_stage.is_some() {
            count += 1;
        }
        if self.period.is_some() {
            count += 1;
        }
        if self.independent_only {
            count += 1;
        }
        if self.crawford.is_some() {
            count += 1;
        }
        if !self.away.trim().is_empty() {
            count += 1;
        }
        if !self.opponent_away.trim().is_empty() {
            count += 1;
        }
        if self.cube_value.is_some() {
            count += 1;
        }
        if self.cube_owner.is_some() {
            count += 1;
        }
        count
    }

    /// Builds removable `AppliedFilterChip` items for all active non-default filters.
    pub fn build_chips(&self, locale: Locale, databases: &[Database]) -> Vec<AppliedFilterChip> {
        let ds = |k: &'static str| I18n::t(locale, "decision-search", k);
        let rm = |k: &'static str| I18n::t(locale, "recurring-mistakes", k);
        let mut chips = Vec::new();
        if let Some(scope) = self.report {
            use neondojo::player_insights::MatchFormatFilter;
            let mut labels = vec![match scope.format {
                MatchFormatFilter::ExactLength(n) => I18n::format_points(locale, i64::from(n)),
                format => I18n::t(
                    locale,
                    "player-directory",
                    match format {
                        MatchFormatFilter::Money => "moneyOnly",
                        MatchFormatFilter::MatchPlay => "matchPlayOnly",
                        _ => "allFormats",
                    },
                )
                .to_owned(),
            }];
            if let Some(n) = scope.last_n_matches {
                labels.push(format!(
                    "{} {n}",
                    I18n::t(locale, "player-insights", "latest")
                ));
            }
            if scope.opponent.is_some() {
                labels.push(I18n::t(locale, "player-insights", "headToHead").to_owned());
            }
            if scope.added_after.is_some() {
                labels.push(I18n::t(locale, "player-insights", "sinceSave").to_owned());
            }
            chips.push(
                AppliedFilterChip::new("report", I18n::t(locale, "player-insights", "tabInsights"))
                    .value(labels.join(" · ")),
            );
        }
        if let Some(db_id) = self.database_id {
            let name = databases
                .iter()
                .find(|d| d.id == db_id)
                .map(|d| database_display_name(d, locale))
                .unwrap_or_else(|| db_id.to_string());
            chips.push(AppliedFilterChip::new("database_id", ds("database")).value(name));
        }
        if let Some(kind) = self.kind {
            let lbl = match kind {
                DecisionKind::Checker => rm("checker"),
                DecisionKind::CubeOffer => rm("cube_offer"),
                DecisionKind::CubeResponse => rm("cube_response"),
            };
            chips.push(AppliedFilterChip::new("kind", ds("kind")).value(lbl));
        }
        if let Some(mk) = self.mistake_kind {
            chips.push(
                AppliedFilterChip::new("mistake_kind", ds("mistake"))
                    .value(mistake_kind_label(locale, mk)),
            );
        }
        if let Some(plan) = self.game_plan {
            chips.push(
                AppliedFilterChip::new("game_plan", ds("plan"))
                    .value(game_plan_label(locale, plan)),
            );
        }
        if let Some(theme) = self.theme {
            chips.push(
                AppliedFilterChip::new("theme", ds("theme"))
                    .value(checker_theme_label(locale, theme)),
            );
        }
        if let Some(note) = self.coach_note {
            chips.push(
                AppliedFilterChip::new("coach_note", ds("coachNote"))
                    .value(coach_note_label(locale, note)),
            );
        }
        if let Some(sit) = self.score_situation {
            chips.push(
                AppliedFilterChip::new("score_situation", ds("scoreSituation"))
                    .value(score_situation_label(locale, sit)),
            );
        }
        if let Some(stage) = self.cube_stage {
            chips.push(
                AppliedFilterChip::new("cube_stage", ds("cubeStage"))
                    .value(cube_stage_label(locale, stage)),
            );
        }
        if let Some(period) = self.period.as_deref() {
            chips.push(
                AppliedFilterChip::new("period", ds("period")).value(period_label(locale, period)),
            );
        }
        if self.independent_only {
            chips.push(
                AppliedFilterChip::new("independent_only", rm("independentOnly")).value(I18n::t(
                    locale,
                    "position-browser",
                    "yes",
                )),
            );
        }
        if let Some(crawford) = self.crawford {
            chips.push(
                AppliedFilterChip::new("crawford", ds("crawfordOnly")).value(if crawford {
                    ds("crawfordYes")
                } else {
                    ds("crawfordNo")
                }),
            );
        }
        if !self.away.trim().is_empty() {
            chips.push(
                AppliedFilterChip::new("away", ds("away")).value(self.away.trim().to_owned()),
            );
        }
        if !self.opponent_away.trim().is_empty() {
            chips.push(
                AppliedFilterChip::new("opponent_away", ds("opponentAway"))
                    .value(self.opponent_away.trim().to_owned()),
            );
        }
        if let Some(val) = self.cube_value {
            chips.push(
                AppliedFilterChip::new("cube_value", ds("cubeValue"))
                    .value(format_int(locale, i64::from(val))),
            );
        }
        if let Some(owner) = self.cube_owner {
            let lbl = ds(match owner {
                CubeOwnerFilter::Own => "ownerSelf",
                CubeOwnerFilter::Opponent => "ownerOpponent",
                CubeOwnerFilter::Centered => "ownerCentered",
            });
            chips.push(AppliedFilterChip::new("cube_owner", ds("cubeOwner")).value(lbl));
        }
        if !self.max_loss.trim().is_empty() {
            chips.push(
                AppliedFilterChip::new("max_loss", ds("maxLoss"))
                    .value(self.max_loss.trim().to_owned()),
            );
        }
        chips
    }
}

/// Complete GPUI All Analyzed Decisions sub-view.
pub struct DecisionSearchView {
    facade: Option<BackendFacade>,
    persist_path: Option<PathBuf>,
    visible: bool,
    initialized: bool,
    dirty: bool,
    player_manually_chosen: bool,
    auto_search_done: bool,

    // Reference data
    databases: Vec<Database>,
    player_picker: PlayerPicker,
    error_thresholds: ErrorThresholds,
    metadata_task: Option<gpui_kit::Task<()>>,
    search_task: Option<gpui_kit::Task<()>>,
    search_generation: u64,

    // Saved Decision Searches
    saved_searches: Vec<SavedDecisionSearch>,
    active_saved_search_id: Option<Uuid>,
    saved_panel_open: bool,
    saved_name_input: Entity<InputState>,
    saved_busy: bool,

    // Filters
    draft: DecisionFilterDraft,
    min_loss_input: Entity<DecimalInput>,
    max_loss_input: Entity<DecimalInput>,
    away_input: Entity<InputState>,
    opponent_away_input: Entity<InputState>,
    more_filters_open: bool,

    // Applied query & results
    pub(super) applied_query: Option<DecisionFilterDraft>,
    pub(super) direction: LossDirection,
    pub(super) sort_column: DecisionTableColumn,
    page: usize,
    page_size: usize,
    total: usize,
    items: Vec<DecisionHitRow>,
    loading: bool,
    error: Option<SharedString>,
    selected_key: Option<String>,
    selected_keys: Vec<String>,
    selected_hit_cache: HashMap<String, DecisionHitRow>,

    // Preview pane & interactive board
    pub(super) blind: bool,
    revealed: bool,
    preview_board: Entity<BoardView>,
    previews: super::comparison::CheckerPreviews,
    highlight_changes: bool,
    explanation: Option<neondojo::move_explanation::MoveExplanation>,
    coaching: (Option<CheckerTheme>, Vec<CoachNote>),
    preview_mode: BoardViewMode,
    preview_show_played: bool,
    preview_bookmarked: Option<bool>,
    bookmark_busy: bool,
    bookmark_read: Option<gpui_kit::Task<()>>,
    splitter: PreviewSplitterState,

    // Table layout & DataTable host
    pub(super) table_layout: DecisionTableLayout,
    pub(super) table_state: Entity<gpui_kit::component::table::TableState<DecisionGrid>>,
    pub(super) table_host: Entity<DecisionSearchTableHost>,
    column_picker_open: bool,

    // Last add-to-deck outcome banner
    pub(super) deck_outcome_banner: Option<SharedString>,

    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<WorkspaceEvent> for DecisionSearchView {}
impl EventEmitter<DecisionSearchEvent> for DecisionSearchView {}

impl DecisionSearchView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_persist_path(None, window, cx)
    }

    pub fn new_with_persist_path(
        persist_path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = current_locale(cx);
        let sep = locale.decimal_separator();
        let app_ctx = cx.try_global::<DesktopAppContext>().cloned();
        let facade = app_ctx.as_ref().and_then(|c| c.facade());
        let thresholds = ErrorThresholds::default();

        let preview_board = cx.new(|cx| themed_board("decision-search-preview-board", cx));

        let weak = cx.weak_entity();
        let ds = |k: &'static str| I18n::t(locale, "decision-search", k);

        let min_loss_input = cx.new(|cx| {
            let w = weak.clone();
            DecimalInput::new(
                DecimalInputConfig::new("decision-min-loss", 0.005)
                    .min(0.0)
                    .max(1000.0)
                    .separator(sep)
                    .placeholder(ds("minLoss"))
                    .width(84.0),
                thresholds.error.to_string(),
                Some(Rc::new(move |val, _, cx| {
                    let s = val.to_string();
                    let _ = w.update(cx, |this, cx| {
                        this.draft.min_loss = Some(s);
                        cx.notify();
                    });
                })),
                window,
                cx,
            )
        });

        let max_loss_input = cx.new(|cx| {
            let w = weak.clone();
            DecimalInput::new(
                DecimalInputConfig::new("decision-max-loss", 0.005)
                    .min(0.0)
                    .max(1000.0)
                    .separator(sep)
                    .placeholder(ds("maxLoss"))
                    .width(84.0),
                "",
                Some(Rc::new(move |val, _, cx| {
                    let s = val.to_string();
                    let _ = w.update(cx, |this, cx| {
                        this.draft.max_loss = s;
                        cx.notify();
                    });
                })),
                window,
                cx,
            )
        });

        let away_input = cx.new(|cx| InputState::new(window, cx).placeholder("1–64"));
        let opponent_away_input = cx.new(|cx| InputState::new(window, cx).placeholder("1–64"));
        let saved_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(ds("searchNamePlaceholder")));

        let mut subscriptions = Vec::new();
        let min_input_state = min_loss_input.read(cx).input_state().clone();
        subscriptions.push(cx.subscribe_in(
            &min_input_state,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_search(cx);
                }
            },
        ));
        let max_input_state = max_loss_input.read(cx).input_state().clone();
        subscriptions.push(cx.subscribe_in(
            &max_input_state,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_search(cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &away_input,
            window,
            |this, state, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    this.draft.away = state.read(cx).value().to_string();
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.submit_search(cx);
                }
                _ => {}
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &opponent_away_input,
            window,
            |this, state, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    this.draft.opponent_away = state.read(cx).value().to_string();
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.submit_search(cx);
                }
                _ => {}
            },
        ));

        let table_state = cx.new(|cx| {
            gpui_kit::component::table::TableState::new(
                DecisionGrid::new(weak.clone(), locale),
                window,
                cx,
            )
            .col_resizable(true)
            .col_movable(false)
            .sortable(false)
        });
        let table_host = cx.new(|cx| DecisionSearchTableHost::new(table_state.clone(), cx));
        subscriptions.push(cx.subscribe(&table_state, Self::on_table_event));
        subscriptions.push(cx.observe_global::<crate::i18n::LocaleGlobal>(|this, cx| {
            this.sync_table(cx);
        }));

        let mut table_layout = DecisionTableLayout::default();
        if let Some(state) = cx.try_global::<LocalUiState>() {
            if !state.positions.decision_visible_columns.is_empty() {
                table_layout.visible_columns = DecisionTableLayout::from_visible_ids(
                    &state.positions.decision_visible_columns,
                );
            }
            if let Some(saved) = state.tables.get("decision-search") {
                table_layout.column_widths.clone_from(&saved.widths);
            }
        }
        let sort = cx
            .try_global::<LocalUiState>()
            .and_then(|state| state.tables.get("decision-search"))
            .and_then(|prefs| prefs.sort.as_ref());
        let sort_column = sort
            .and_then(|sort| DecisionTableColumn::from_id(&sort.column))
            .unwrap_or(DecisionTableColumn::Loss);
        let direction = if sort.is_some_and(|sort| !sort.descending) {
            LossDirection::Asc
        } else {
            LossDirection::Desc
        };

        let splitter = PreviewSplitterState::new(persist_path.clone(), cx);

        let view = Self {
            facade,
            persist_path,
            visible: false,
            initialized: false,
            dirty: false,
            player_manually_chosen: false,
            auto_search_done: false,
            databases: Vec::new(),
            player_picker: PlayerPicker::new(window, cx, |v, player, cx| {
                v.player_manually_chosen = true;
                v.draft.report = None;
                v.draft.player = player;
                cx.notify();
            }),
            error_thresholds: thresholds,
            metadata_task: None,
            search_task: None,
            search_generation: 0,
            saved_searches: Vec::new(),
            active_saved_search_id: None,
            saved_panel_open: false,
            saved_name_input,
            saved_busy: false,
            draft: DecisionFilterDraft::default(),
            min_loss_input,
            max_loss_input,
            away_input,
            opponent_away_input,
            more_filters_open: false,
            applied_query: None,
            direction,
            sort_column,
            page: 1,
            page_size: saved_page_size("decision-search", cx),
            total: 0,
            items: Vec::new(),
            loading: false,
            error: None,
            selected_key: None,
            selected_keys: Vec::new(),
            selected_hit_cache: HashMap::new(),
            blind: false,
            revealed: false,
            preview_board,
            previews: Default::default(),
            highlight_changes: false,
            explanation: None,
            coaching: Default::default(),
            preview_mode: BoardViewMode::Arrows,
            preview_show_played: false,
            preview_bookmarked: None,
            bookmark_busy: false,
            bookmark_read: None,
            splitter,
            table_layout,
            table_state,
            table_host,
            column_picker_open: false,
            deck_outcome_banner: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        view.sync_table(cx);
        view
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        if visible {
            self.splitter.reload(cx);
            if self.facade.is_none() {
                self.facade = cx
                    .try_global::<DesktopAppContext>()
                    .and_then(|c| c.facade());
            }
            if (!self.initialized || self.dirty)
                && self.metadata_task.is_none()
                && self.facade.is_some()
            {
                let needs_requery = self.dirty && self.applied_query.is_some();
                self.dirty = false;
                self.bootstrap_and_autosearch(cx);
                if needs_requery {
                    self.execute_search(cx);
                }
            }
        }
        cx.notify();
    }

    /// Refreshes databases, players, saved searches, and active results immediately
    /// when visible, or marks stale for the next `set_visible(true)`.
    pub fn mark_dirty_or_refresh(&mut self, cx: &mut Context<Self>) {
        if self.visible && self.facade.is_some() {
            self.dirty = false;
            self.bootstrap_and_autosearch(cx);
            if self.applied_query.is_some() {
                self.execute_search(cx);
            }
        } else {
            self.dirty = true;
        }
    }

    pub fn reload_preview_width(&mut self, cx: &mut Context<Self>) {
        self.splitter.reload(cx);
        cx.notify();
    }

    pub fn toggle_preview_bookmark_shortcut(&mut self, cx: &mut Context<Self>) {
        self.toggle_preview_bookmark(cx);
    }

    /// Test & inspection helpers.
    pub fn set_items_for_test(&mut self, items: Vec<DecisionHitRow>, cx: &mut Context<Self>) {
        self.total = items.len();
        self.selected_key = items.first().map(DecisionHitRow::ref_key);
        self.items = items;
        self.sync_table(cx);
        self.sync_preview_board(cx);
        cx.notify();
    }

    pub fn draft(&self) -> &DecisionFilterDraft {
        &self.draft
    }

    pub fn applied_draft(&self) -> Option<&DecisionFilterDraft> {
        self.applied_query.as_ref()
    }

    pub(super) fn error_thresholds(&self) -> ErrorThresholds {
        self.error_thresholds
    }

    pub(super) fn active_preview_ref_key(&self) -> Option<String> {
        self.active_preview().map(DecisionHitRow::ref_key)
    }

    pub(super) fn selected_keys(&self) -> &[String] {
        &self.selected_keys
    }

    pub(super) fn toggle_selection(
        &mut self,
        keys: &[String],
        checked: bool,
        cx: &mut Context<Self>,
    ) {
        if checked {
            let mut present: HashSet<String> = self.selected_keys.iter().cloned().collect();
            for key in keys {
                if self.selected_keys.len() >= POSITION_SELECTION_LIMIT {
                    break;
                }
                if present.insert(key.clone()) {
                    self.selected_keys.push(key.clone());
                    if let Some(hit) = self.items.iter().find(|h| h.ref_key() == *key) {
                        self.selected_hit_cache.insert(key.clone(), hit.clone());
                    }
                }
            }
        } else {
            let remove: HashSet<&str> = keys.iter().map(String::as_str).collect();
            self.selected_keys.retain(|k| !remove.contains(k.as_str()));
            for key in keys {
                self.selected_hit_cache.remove(key);
            }
        }
        self.table_host.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selected_keys.clear();
        self.selected_hit_cache.clear();
        self.table_host.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub(super) fn select_row_by_key(
        &mut self,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        if let Some(idx) = self.items.iter().position(|h| h.ref_key() == key)
            && self.table_state.read(cx).selected_row() != Some(idx)
        {
            self.table_state
                .update(cx, |t, cx| t.set_selected_row(idx, cx));
        }
        self.select_row_key_only(key, cx);
    }

    // TableState::set_selected_row emits SelectRow even for the current index.
    // The subscriber must only update the preview, never write back to the table.
    pub(super) fn select_row_key_only(&mut self, key: String, cx: &mut Context<Self>) {
        if self.selected_key.as_ref() == Some(&key) {
            return;
        }
        self.selected_key = Some(key);
        self.table_host.update(cx, |_, cx| cx.notify());
        self.sync_preview_board(cx);
        cx.notify();
    }

    pub fn open_hit_in_analysis(&self, hit: &DecisionHitRow, cx: &mut Context<Self>) {
        if let Some(ev) = hit.to_open_analysis_event() {
            cx.emit(ev);
        }
    }

    pub fn items(&self) -> &[DecisionHitRow] {
        &self.items
    }

    /// Focuses the visible primary decision-search filter control (`⌘F`),
    /// never a hidden control inside collapsed `More filters`.
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.min_loss_input
            .update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn practicable_page_items(&self) -> Vec<DecisionHitRow> {
        if !self.selected_keys.is_empty() {
            let selected: Vec<DecisionHitRow> = self
                .selected_keys
                .iter()
                .filter_map(|k| self.selected_hit_cache.get(k))
                .filter(|h| h.practicable)
                .take(MAX_PRACTICE_ERRORS)
                .cloned()
                .collect();
            return selected;
        }
        self.items
            .iter()
            .filter(|h| h.practicable)
            .take(MAX_PRACTICE_ERRORS)
            .cloned()
            .collect()
    }

    fn selected_or_page_refs(&self) -> Vec<MistakeReference> {
        if !self.selected_keys.is_empty() {
            return self
                .selected_keys
                .iter()
                .filter_map(|k| self.selected_hit_cache.get(k))
                .take(POSITION_SELECTION_LIMIT)
                .map(|h| h.reference.clone())
                .collect();
        }
        self.items
            .iter()
            .take(POSITION_SELECTION_LIMIT)
            .map(|h| h.reference.clone())
            .collect()
    }

    pub(super) fn active_preview(&self) -> Option<&DecisionHitRow> {
        self.selected_key
            .as_deref()
            .and_then(|k| self.items.iter().find(|h| h.ref_key() == k))
            .or_else(|| self.items.first())
    }

    pub(super) fn set_blind(&mut self, blind: bool, cx: &mut Context<Self>) {
        self.blind = blind;
        self.revealed = false;
        self.update_board(cx);
        self.sync_table(cx);
        if self.visible {
            self.execute_search(cx);
        } else if self.applied_query.is_some() {
            self.dirty = true;
        }
        cx.notify();
    }

    fn sync_preview_board(&mut self, cx: &mut Context<Self>) {
        self.revealed = false;
        self.explanation = None;
        self.previews = Default::default();
        self.coaching = Default::default();
        self.bookmark_read = None;
        self.preview_bookmarked = None;
        let Some(hit) = self.active_preview().cloned() else {
            return;
        };
        self.coaching = hit.resolved_theme_and_notes();
        if hit.kind == "checker" {
            self.previews =
                super::comparison::CheckerPreviews::new(&hit.position, &hit.played, &hit.best);
            let bp = position_to_board_position(&hit.position, true);
            if hit.best != hit.played
                && let [a, b, ..] = bp.dice.as_slice()
            {
                self.explanation = explain_checker_plays(
                    bp.board,
                    i32::from(bp.player),
                    [i32::from(*a), i32::from(*b)],
                    &hit.best,
                    &hit.played,
                )
                .ok();
            }
        }
        self.load_preview_bookmark_state(&hit, cx);
        self.update_board(cx);
    }

    fn update_board(&mut self, cx: &mut Context<Self>) {
        let Some(hit) = self.active_preview() else {
            return;
        };
        let bp = position_to_board_position(&hit.position, true);
        let white = hit.players[0].clone();
        let black = hit.players[1].clone();
        let pending_cube = hit.kind == "cube_response";

        let hidden = self.blind && !self.revealed;
        let preview = if hidden {
            None
        } else if self.preview_show_played {
            self.previews.played.clone()
        } else {
            self.previews.best.clone()
        };
        let markers = self
            .previews
            .after
            .as_ref()
            .filter(|_| self.highlight_changes && !hidden)
            .map(|[a, b]| {
                (
                    super::comparison::changed_points(a, b, hit.position.player),
                    NeonTheme::current_palette(cx).accent,
                )
            });
        let mode = if preview.is_some() {
            self.preview_mode
        } else {
            BoardViewMode::Before
        };

        self.preview_board.update(cx, |bv, cx| {
            bv.set_show_pip_counts(true, cx);
            bv.set_position(bp, cx);
            bv.set_players(white, black, cx);
            bv.set_cube_offer_pending(pending_cube, cx);
            bv.set_preview(preview, mode, cx);
            bv.set_review_points(markers, cx);
        });
    }

    fn load_preview_bookmark_state(&mut self, hit: &DecisionHitRow, cx: &mut Context<Self>) {
        if !hit.has_position() {
            self.preview_bookmarked = None;
            return;
        }
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let pos_id = hit.position.id;
        let Some(task) = spawn_facade_read(cx, move || async move {
            facade.get_position_bookmark(pos_id).await
        }) else {
            return;
        };
        self.bookmark_read = Some(cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |view, cx| {
                view.bookmark_read = None;
                if view
                    .active_preview()
                    .is_some_and(|hit| hit.position.id == pos_id)
                {
                    view.preview_bookmarked = result
                        .ok()
                        .and_then(Result::ok)
                        .map(|bookmark| bookmark.saved);
                }
                cx.notify();
            });
        }));
    }

    fn toggle_preview_bookmark(&mut self, cx: &mut Context<Self>) {
        let Some(hit) = self.active_preview().cloned() else {
            return;
        };
        if !hit.has_position() || self.bookmark_busy {
            return;
        }
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let Some(currently_saved) = self.preview_bookmarked else {
            self.load_preview_bookmark_state(&hit, cx);
            cx.notify();
            return;
        };
        let pos_id = hit.position.id;
        self.bookmark_busy = true;
        let Some(task) = spawn_facade_write(cx, move || async move {
            if currently_saved {
                facade.unbookmark_position(pos_id).await.map(|()| false)
            } else {
                facade.bookmark_position(pos_id).await.map(|_| true)
            }
        }) else {
            self.bookmark_busy = false;
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let result = task.await;
            let _ = weak.update(cx, |view, cx| {
                view.bookmark_busy = false;
                if view
                    .active_preview()
                    .is_some_and(|hit| hit.position.id == pos_id)
                {
                    view.bookmark_read = None;
                    view.preview_bookmarked = result.ok().and_then(Result::ok);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Loads scoped players, databases, error thresholds, and saved decision searches.
    fn bootstrap_and_autosearch(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let database_id = self.draft.database_id;
        let Some(task) = spawn_facade_read(cx, move || async move {
            let players = facade
                .list_recurring_mistakes(MistakesQuery {
                    database_id,
                    ..MistakesQuery::default()
                })
                .await?;
            let databases = facade.list_databases().await?;
            let thresholds = facade
                .get_configuration()
                .await?
                .current_configuration
                .analysis
                .error_thresholds;
            let saved = facade
                .list_saved_decision_searches()
                .await
                .unwrap_or_default();
            Ok((players, databases, thresholds, saved))
        }) else {
            return;
        };
        self.error = None;
        self.metadata_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                view.metadata_task = None;
                let locale = current_locale(cx);
                match result {
                    Ok(Ok((players, databases, thresholds, saved))) => {
                        view.initialized = true;
                        view.databases = databases;
                        view.error_thresholds = thresholds;
                        view.saved_searches = saved;
                        view.apply_players(players.players, players.resolved_player, cx);
                    }
                    Ok(Err(err)) => {
                        view.initialized = false;
                        view.error = Some(format_domain_error(locale, &err).into());
                    }
                    Err(_) => {
                        view.initialized = false;
                        view.error = Some(I18n::t(locale, "app", "error.invalidResponse").into());
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Follows My player profile until the user picks a player or searches
    /// across all players. A shown result is searched again for the new player.
    fn apply_players(
        &mut self,
        players: Vec<String>,
        resolved: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.player_manually_chosen {
            if self.applied_query.is_none() && !players.contains(&self.draft.player) {
                self.draft.player.clear();
            }
        } else if let Some(applied) = &mut self.applied_query {
            if let Some(player) = resolved
                && !applied.player.is_empty()
                && applied.player != player
            {
                applied.player.clone_from(&player);
                self.draft.player = player;
                self.clear_selection(cx);
                self.selected_key = None;
                self.items.clear();
                self.sync_table(cx);
                self.page = 1;
                self.execute_search(cx);
            }
        } else if resolved.is_some() || !players.contains(&self.draft.player) {
            self.draft.player = resolved.unwrap_or_default();
        }
        self.player_picker.set_players(players);
        if !self.auto_search_done && !self.player_manually_chosen && !self.draft.player.is_empty() {
            self.auto_search_done = true;
            self.submit_search(cx);
        }
    }

    pub(super) fn batch_ids(&self) -> Vec<Uuid> {
        let mut seen = HashSet::new();
        self.selected_keys
            .iter()
            .filter_map(|key| self.selected_hit_cache.get(key))
            .filter(|h| {
                h.kind == "checker"
                    && h.has_position()
                    && matches!(h.position.dice.as_slice(), [1..=6, 1..=6])
            })
            .map(|h| h.position.id)
            .filter(|id| seen.insert(*id))
            .collect()
    }

    pub(super) fn apply_pattern(
        &mut self,
        pattern: DecisionFilterDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_saved_search_id = None;
        self.draft = pattern;
        self.sync_inputs_from_draft(window, cx);
        self.submit_search(cx);
    }

    fn sync_inputs_from_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let min_loss_display = self
            .draft
            .min_loss
            .clone()
            .unwrap_or_else(|| self.error_thresholds.error.to_string());
        let max_loss_display = self.draft.max_loss.clone();
        let away = self.draft.away.clone();
        let opp_away = self.draft.opponent_away.clone();
        self.min_loss_input.update(cx, |i, cx| {
            i.set_canonical_value(&min_loss_display, window, cx)
        });
        self.max_loss_input.update(cx, |i, cx| {
            i.set_canonical_value(&max_loss_display, window, cx)
        });
        self.away_input
            .update(cx, |i, cx| i.set_value(away, window, cx));
        self.opponent_away_input
            .update(cx, |i, cx| i.set_value(opp_away, window, cx));
    }

    /// Applies a cross-workspace search preset (e.g. from Players → Insights or
    /// Study → Recurring Mistakes), preserving ALL 12 preset fields, updating
    /// filter controls, and executing the search.
    pub fn apply_preset(
        &mut self,
        preset: DecisionSearchPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.facade.is_none() {
            self.facade = cx
                .try_global::<DesktopAppContext>()
                .and_then(|c| c.facade());
        }

        let effective_mistake = preset.mistake_kind.or(preset.cube_error);
        let effective_kind = preset
            .kind
            .or(match effective_mistake {
                Some(MistakeKind::Checker) => Some(DecisionKind::Checker),
                Some(MistakeKind::MissedDouble | MistakeKind::PrematureDouble) => {
                    Some(DecisionKind::CubeOffer)
                }
                Some(MistakeKind::WrongTake | MistakeKind::WrongPass) => {
                    Some(DecisionKind::CubeResponse)
                }
                Some(MistakeKind::UnclassifiedCube) | None => None,
            })
            .or_else(|| {
                (preset.checker_theme.is_some() || preset.coach_note.is_some())
                    .then_some(DecisionKind::Checker)
            });

        let database_changed = self.draft.database_id != preset.database_id;
        let next_player = preset
            .player_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if let Some(player) = next_player {
            self.draft.player = player;
            self.player_manually_chosen = true;
            self.auto_search_done = true;
        }

        self.active_saved_search_id = None;
        self.draft.database_id = preset.database_id;
        self.draft.kind = effective_kind;
        self.draft.mistake_kind = effective_mistake;
        self.draft.game_plan = preset.game_plan;
        self.draft.theme = preset.checker_theme;
        self.draft.coach_note = preset.coach_note;
        self.draft.score_situation = preset.score_situation;
        self.draft.cube_stage = preset.cube_stage;
        self.draft.report = preset.report;
        self.draft.crawford = None;
        self.draft.independent_only = preset.independent_only.unwrap_or(false);
        self.draft.period = preset
            .period
            .as_deref()
            .map(str::trim)
            .filter(|p| matches!(*p, "month" | "quarter" | "year"))
            .map(str::to_owned);
        self.draft.min_loss = preset.min_loss.map(|v| v.to_string());
        self.draft.max_loss.clear();
        self.draft.away.clear();
        self.draft.opponent_away.clear();
        self.draft.cube_value = None;
        self.draft.cube_owner = None;

        self.sync_inputs_from_draft(window, cx);
        self.submit_search(cx);
        if (!self.initialized || database_changed)
            && self.metadata_task.is_none()
            && self.facade.is_some()
        {
            self.bootstrap_and_autosearch(cx);
        }
        cx.notify();
    }

    pub fn apply_saved_search(
        &mut self,
        saved: &SavedDecisionSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let database_changed = self.draft.database_id != saved.definition.query.database_id;
        self.draft = DecisionFilterDraft::from_saved(&saved.definition);
        self.active_saved_search_id = Some(saved.id);
        self.player_manually_chosen = true;
        self.auto_search_done = true;
        self.saved_name_input
            .update(cx, |i, cx| i.set_value(saved.name.clone(), window, cx));
        self.sync_inputs_from_draft(window, cx);
        self.submit_search(cx);
        if database_changed && self.metadata_task.is_none() && self.facade.is_some() {
            self.bootstrap_and_autosearch(cx);
        }
        cx.notify();
    }

    fn save_current_search(&mut self, update_existing: bool, cx: &mut Context<Self>) {
        if self.saved_busy {
            return;
        }
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let name = self.saved_name_input.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return;
        }
        let Some(definition) = self
            .draft
            .to_saved_definition(self.error_thresholds.error, self.direction)
        else {
            return;
        };
        let active_existing = update_existing
            .then_some(self.active_saved_search_id)
            .flatten()
            .and_then(|id| self.saved_searches.iter().find(|s| s.id == id).cloned());

        self.saved_busy = true;
        let Some(task) = spawn_facade_write(cx, move || async move {
            if let Some(existing) = active_existing {
                facade
                    .update_saved_decision_search(
                        existing.id,
                        UpdateDecisionSearch {
                            name,
                            definition,
                            expected_version: existing.version,
                        },
                    )
                    .await
            } else {
                facade
                    .save_decision_search(CreateDecisionSearch { name, definition })
                    .await
            }
        }) else {
            self.saved_busy = false;
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                view.saved_busy = false;
                let locale = current_locale(cx);
                match result {
                    Ok(Ok(saved)) => {
                        view.active_saved_search_id = Some(saved.id);
                        if let Some(slot) =
                            view.saved_searches.iter_mut().find(|s| s.id == saved.id)
                        {
                            *slot = saved;
                        } else {
                            view.saved_searches.push(saved);
                            view.saved_searches.sort_by_key(|a| a.name.to_lowercase());
                        }
                        cx.emit(WorkspaceEvent::ShowNotice(AppNotice {
                            id: SharedString::from("decision-search-saved"),
                            kind: BannerKind::Success,
                            title: None,
                            message: AppNoticeText::localized("decision-search", "searchSaved"),
                            dismissible: true,
                        }));
                    }
                    Ok(Err(err)) => {
                        view.error = Some(format_domain_error(locale, &err).into());
                    }
                    Err(_) => {
                        view.error = Some(I18n::t(locale, "app", "error.invalidResponse").into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn delete_saved_search(&mut self, id: Uuid, version: i64, cx: &mut Context<Self>) {
        if self.saved_busy {
            return;
        }
        let Some(facade) = self.facade.clone() else {
            return;
        };
        self.saved_busy = true;
        let Some(task) = spawn_facade_write(cx, move || async move {
            facade.delete_saved_decision_search(id, version).await
        }) else {
            self.saved_busy = false;
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                view.saved_busy = false;
                let locale = current_locale(cx);
                match result {
                    Ok(Ok(())) => {
                        view.saved_searches.retain(|s| s.id != id);
                        if view.active_saved_search_id == Some(id) {
                            view.active_saved_search_id = None;
                        }
                        cx.emit(WorkspaceEvent::ShowNotice(AppNotice {
                            id: SharedString::from("decision-search-deleted"),
                            kind: BannerKind::Info,
                            title: None,
                            message: AppNoticeText::localized("decision-search", "searchDeleted"),
                            dismissible: true,
                        }));
                    }
                    Ok(Err(err)) => {
                        view.error = Some(format_domain_error(locale, &err).into());
                    }
                    Err(err) => {
                        view.error = Some(format_task_interruption(locale, &err).into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn remove_filter_chip(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut database_changed = false;
        match key {
            "database_id" => {
                self.draft.database_id = None;
                database_changed = true;
            }
            "report" => self.draft.report = None,
            "kind" => self.draft.kind = None,
            "mistake_kind" => self.draft.mistake_kind = None,
            "game_plan" => self.draft.game_plan = None,
            "theme" => self.draft.theme = None,
            "coach_note" => self.draft.coach_note = None,
            "score_situation" => self.draft.score_situation = None,
            "cube_stage" => self.draft.cube_stage = None,
            "period" => self.draft.period = None,
            "independent_only" => self.draft.independent_only = false,
            "crawford" => self.draft.crawford = None,
            "away" => {
                self.draft.away.clear();
                self.away_input
                    .update(cx, |i, cx| i.set_value(String::new(), window, cx));
            }
            "opponent_away" => {
                self.draft.opponent_away.clear();
                self.opponent_away_input
                    .update(cx, |i, cx| i.set_value(String::new(), window, cx));
            }
            "cube_value" => self.draft.cube_value = None,
            "cube_owner" => self.draft.cube_owner = None,
            "max_loss" => {
                self.draft.max_loss.clear();
                self.max_loss_input
                    .update(cx, |i, cx| i.set_canonical_value("", window, cx));
            }
            _ => return,
        }
        if database_changed && self.facade.is_some() {
            self.bootstrap_and_autosearch(cx);
        }
        self.submit_search(cx);
        cx.notify();
    }

    pub fn submit_search(&mut self, cx: &mut Context<Self>) {
        if self
            .draft
            .to_query(
                self.error_thresholds.error,
                self.direction,
                1,
                self.page_size,
            )
            .is_none()
        {
            return;
        }
        if self.applied_query.as_ref() != Some(&self.draft) {
            self.clear_selection(cx);
            self.selected_key = None;
            self.items.clear();
            self.sync_table(cx);
        }
        self.applied_query = Some(self.draft.clone());
        self.page = 1;
        self.execute_search(cx);
    }

    pub fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let database_changed = self.draft.database_id.is_some();
        let keep_player = self.draft.player.clone();
        self.active_saved_search_id = None;
        self.draft = DecisionFilterDraft {
            player: keep_player,
            ..DecisionFilterDraft::default()
        };
        if database_changed {
            self.bootstrap_and_autosearch(cx);
        }
        self.sync_inputs_from_draft(window, cx);
        if self.applied_query.is_some() {
            self.submit_search(cx);
        }
        cx.notify();
    }

    fn set_quick_min_loss(&mut self, value: f64, window: &mut Window, cx: &mut Context<Self>) {
        let canonical = if value == 0.0 {
            "0".to_owned()
        } else {
            format!("{value:.3}")
        };
        self.draft.min_loss = Some(canonical.clone());
        self.min_loss_input
            .update(cx, |i, cx| i.set_canonical_value(&canonical, window, cx));
        self.submit_search(cx);
        cx.notify();
    }

    pub fn toggle_sort(&mut self, column: DecisionTableColumn, cx: &mut Context<Self>) {
        if self.blind {
            return;
        }
        self.direction = if column == self.sort_column {
            match self.direction {
                LossDirection::Desc => LossDirection::Asc,
                LossDirection::Asc => LossDirection::Desc,
            }
        } else if column == DecisionTableColumn::Loss {
            LossDirection::Desc
        } else {
            LossDirection::Asc
        };
        self.sort_column = column;
        self.persist_table_preferences(cx);
        self.page = 1;
        self.sync_table(cx);
        if self.applied_query.is_some() {
            self.execute_search(cx);
        }
        cx.notify();
    }

    pub(super) fn persist_table_preferences(&self, cx: &mut App) {
        crate::ui::table::update_preferences("decision-search", cx, |prefs| {
            prefs.sort = Some(crate::local_state::TableSort::new(
                self.sort_column.id(),
                self.direction == LossDirection::Desc,
            ));
            prefs.widths.clone_from(&self.table_layout.column_widths);
        });
        let visible_ids = self.table_layout.visible_column_ids();
        save_positions_pref(self.persist_path.as_deref(), cx, |prefs| {
            prefs.decision_visible_columns = visible_ids;
        });
    }

    pub fn go_to_page(&mut self, page: usize, cx: &mut Context<Self>) {
        self.page = page.max(1);
        if self.applied_query.is_some() {
            self.execute_search(cx);
        }
        cx.notify();
    }

    fn execute_search(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let Some(applied) = &self.applied_query else {
            return;
        };
        let Some(mut query) = applied.to_query(
            self.error_thresholds.error,
            self.direction,
            self.page,
            self.page_size,
        ) else {
            return;
        };
        let sort = if self.blind {
            query.direction = Some(LossDirection::Asc);
            DecisionTableColumn::Move.sort()
        } else {
            self.sort_column.sort()
        };
        let generation = self.begin_search();
        let Some(task) = spawn_facade_read(cx, move || async move {
            facade.search_decisions_sorted(query, sort).await
        }) else {
            self.loading = false;
            return;
        };
        self.search_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                let locale = current_locale(cx);
                let page = match result {
                    Ok(result) => result.map_err(|e| format_domain_error(locale, &e).into()),
                    Err(_) => Err(I18n::t(locale, "app", "error.invalidResponse").into()),
                };
                view.apply_search_page(generation, page, cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn begin_search(&mut self) -> u64 {
        self.loading = true;
        self.error = None;
        self.search_generation += 1;
        self.search_generation
    }

    pub(super) fn apply_search_page(
        &mut self,
        generation: u64,
        page: Result<DecisionSearchPage, SharedString>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.search_generation {
            return;
        }
        self.loading = false;
        let result = page.and_then(|page| {
            let items = page
                .items
                .into_iter()
                .map(serde_json::from_value)
                .collect::<Result<Vec<DecisionHitRow>, _>>()
                .map_err(|err| {
                    tracing::warn!(%err, "Could not read analyzed decision");
                    SharedString::from(I18n::t(current_locale(cx), "app", "error.invalidResponse"))
                })?;
            Ok((items, page.total, page.page))
        });
        match result {
            Ok((items, total, page)) => {
                for item in &items {
                    let key = item.ref_key();
                    if self.selected_hit_cache.contains_key(&key) {
                        self.selected_hit_cache.insert(key, item.clone());
                    }
                }
                self.items = items;
                self.total = total;
                self.page = page;
                self.error = None;
                if !self
                    .items
                    .iter()
                    .any(|item| Some(item.ref_key()) == self.selected_key)
                {
                    self.selected_key = self.items.first().map(DecisionHitRow::ref_key);
                }
            }
            Err(error) => {
                self.items.clear();
                self.selected_key = None;
                self.total = 0;
                self.error = Some(error);
            }
        }
        self.sync_table(cx);
        self.sync_preview_board(cx);
    }

    fn open_add_to_deck_dialog(
        &mut self,
        references: Vec<MistakeReference>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if references.is_empty() {
            return;
        }
        let capped: Vec<MistakeReference> = references
            .into_iter()
            .take(POSITION_SELECTION_LIMIT)
            .collect();
        let locale = current_locale(cx);
        let busy = ModalBusyLock::new_entity(false, cx);
        let parent = cx.entity();
        let facade = self.facade.clone();
        let dialog = cx.new(|cx| {
            DecisionDeckDialogView::new(facade, capped, busy.clone(), parent, window, cx)
        });
        let body = dialog.clone();
        open_library_dialog(
            window,
            cx,
            I18n::t(locale, "position-browser", "addToDeck"),
            busy,
            move |_, _| body.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        );
    }

    fn open_practice_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.practice_questions(self.practicable_page_items(), window, cx);
    }

    pub(super) fn practice_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(hit) = self.active_preview().filter(|h| h.practicable).cloned() {
            self.practice_questions(vec![hit], window, cx);
        }
    }

    fn practice_questions(
        &mut self,
        questions: Vec<DecisionHitRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if questions.is_empty() {
            return;
        }
        let busy = ModalBusyLock::new_entity(false, cx);
        let facade = self.facade.clone();
        let dialog = cx
            .new(|cx| DecisionPracticeDialogView::new(facade, questions, busy.clone(), window, cx));
        DecisionPracticeDialogView::open_modal(dialog, busy, window, cx);
    }

    fn open_position_editor(&mut self, pos_id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        crate::workspaces::position_editor::open(
            Some(pos_id),
            move |position, cx| {
                view.update(cx, |_, cx| {
                    cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                        match_id: position.match_uuid,
                        game_no: Some(position.game_no),
                        position_id: Some(position.id),
                        decision_no: None,
                    });
                });
            },
            window,
            cx,
        );
    }

    fn move_selection(&mut self, next: usize, cx: &mut Context<Self>) {
        let Some(hit) = self.items.get(next) else {
            return;
        };
        self.selected_key = Some(hit.ref_key());
        self.table_state.update(cx, |t, cx| {
            t.set_selected_row(next, cx);
            t.scroll_to_row(next, cx);
        });
        self.table_host.update(cx, |_, cx| cx.notify());
        self.sync_preview_board(cx);
        cx.notify();
    }

    fn handle_table_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.items.is_empty() {
            return;
        }
        let current = self
            .selected_key
            .as_deref()
            .and_then(|k| self.items.iter().position(|h| h.ref_key() == k))
            .unwrap_or(0);
        match event.keystroke.key.as_str() {
            "up" | "k" => {
                self.move_selection(current.saturating_sub(1), cx);
                cx.stop_propagation();
            }
            "down" | "j" => {
                self.move_selection((current + 1).min(self.items.len() - 1), cx);
                cx.stop_propagation();
            }
            "home" => {
                self.move_selection(0, cx);
                cx.stop_propagation();
            }
            "end" => {
                self.move_selection(self.items.len() - 1, cx);
                cx.stop_propagation();
            }
            "left" | "right" | "v" if !self.blind || self.revealed => {
                match event.keystroke.key.as_str() {
                    "v" => {
                        self.preview_mode = match self.preview_mode {
                            BoardViewMode::Before => BoardViewMode::Arrows,
                            BoardViewMode::Arrows => BoardViewMode::After,
                            BoardViewMode::After => BoardViewMode::Before,
                        }
                    }
                    key => self.preview_show_played = key == "left",
                }
                self.update_board(cx);
                cx.notify();
                cx.stop_propagation();
            }
            "space" => {
                if let Some(hit) = self.items.get(current) {
                    let key = hit.ref_key();
                    let next_checked = !self.selected_keys.contains(&key);
                    self.toggle_selection(&[key], next_checked, cx);
                    cx.stop_propagation();
                }
            }
            "enter" => {
                if let Some(hit) = self.items.get(current).cloned() {
                    self.open_hit_in_analysis(&hit, cx);
                    cx.stop_propagation();
                }
            }
            _ => {}
        }
    }

    fn render_filter_bar(
        &mut self,
        p: NeonPalette,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ent = cx.entity();
        let ds = |k: &'static str| I18n::t(locale, "decision-search", k);
        let rm = |k: &'static str| I18n::t(locale, "recurring-mistakes", k);
        let pb = |k: &'static str| I18n::t(locale, "position-browser", k);

        let player_picker = self.player_picker.render_with_placeholder(
            "ds-player",
            &self.draft.player,
            ds("allPlayers"),
            locale,
            p,
            window,
            cx,
        );

        let current_min_loss = self
            .draft
            .min_loss
            .as_deref()
            .and_then(|s| neondojo_i18n::canonical_decimal(s).parse::<f64>().ok())
            .unwrap_or(self.error_thresholds.error);
        let err_th = self.error_thresholds.error;
        let blund_th = self.error_thresholds.blunder;

        let quick_loss_chip = |id: &'static str, label: String, threshold: f64, active: bool| {
            let ent_q = ent.clone();
            gpui_kit::base::Button::new(id)
                .px(px(7.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(if active { p.accent } else { p.control_border })
                .bg(if active { p.selected } else { p.surface_alt })
                .text_meta()
                .tabular_nums()
                .text_color(if active { p.accent } else { p.muted })
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    ent_q.update(cx, |v, cx| v.set_quick_min_loss(threshold, window, cx));
                })
                .child(label)
        };

        let quick_chips = div()
            .h_flex()
            .items_center()
            .gap(px(4.0))
            .child(quick_loss_chip(
                "ds-loss-chip-all",
                ds("lossAll").to_owned(),
                0.0,
                current_min_loss <= 1e-9,
            ))
            .child(quick_loss_chip(
                "ds-loss-chip-error",
                I18n::format(
                    locale,
                    "decision-search",
                    "lossError",
                    &[(
                        "threshold",
                        Param::from(format_decimal(locale, err_th, 3, 3)),
                    )],
                ),
                err_th,
                (current_min_loss - err_th).abs() < 1e-6,
            ))
            .child(quick_loss_chip(
                "ds-loss-chip-blunder",
                I18n::format(
                    locale,
                    "decision-search",
                    "lossBlunder",
                    &[(
                        "threshold",
                        Param::from(format_decimal(locale, blund_th, 3, 3)),
                    )],
                ),
                blund_th,
                (current_min_loss - blund_th).abs() < 1e-6,
            ));

        let can_search = self
            .draft
            .to_query(
                self.error_thresholds.error,
                self.direction,
                1,
                self.page_size,
            )
            .is_some();

        let more_count = self.draft.active_more_filter_count();
        let more_label = if more_count > 0 {
            format!("{} ({more_count})", pb("filters"))
        } else {
            pb("filters").to_owned()
        };
        let saved_label = if self.saved_searches.is_empty() {
            ds("savedSearches").to_owned()
        } else {
            format!("{} ({})", ds("savedSearches"), self.saved_searches.len())
        };

        // Row 1: Player + Loss quick chips + Min/Max + Search + More filters (n) + Saved + Clear
        let row1 = div()
            .h_flex()
            .flex_wrap()
            .items_end()
            .gap(px(8.0))
            // Leaves room for Clear in the same row at 1240 px in German.
            .child(div().w(px(180.0)).child(player_picker))
            .child(
                div()
                    .v_flex()
                    .gap(px(2.0))
                    .child(div().text_meta().text_color(p.muted).child(ds("minLoss")))
                    .child(self.min_loss_input.clone()),
            )
            .child(
                div()
                    .v_flex()
                    .gap(px(2.0))
                    .child(div().text_meta().text_color(p.muted).child(ds("maxLoss")))
                    .child(self.max_loss_input.clone()),
            )
            .child(div().pb(px(3.0)).child(quick_chips))
            .child({
                let ent_s = ent.clone();
                ActionButton::new("ds-search-submit")
                    .icon(ActionIconName::Search)
                    .label(ds("search"))
                    .primary()
                    .disabled(!can_search || self.loading)
                    .palette(p)
                    .on_click(move |_, _, cx| ent_s.update(cx, |v, cx| v.submit_search(cx)))
            })
            .child({
                let ent_m = ent.clone();
                crate::ui::panel_toggle(
                    "ds-more-filters-btn",
                    more_label,
                    Some(ActionIconName::Filter),
                    self.more_filters_open,
                )
                .on_click(move |_, _, cx| {
                    ent_m.update(cx, |v, cx| {
                        v.more_filters_open = !v.more_filters_open;
                        cx.notify();
                    });
                })
            })
            .child({
                let ent_sv = ent.clone();
                crate::ui::panel_toggle(
                    "ds-saved-searches-btn",
                    saved_label,
                    Some(ActionIconName::Bookmark),
                    self.saved_panel_open,
                )
                .on_click(move |_, _, cx| {
                    ent_sv.update(cx, |v, cx| {
                        v.saved_panel_open = !v.saved_panel_open;
                        cx.notify();
                    });
                })
            })
            .child({
                let ent_c = ent.clone();
                ActionButton::new("ds-clear-btn")
                    .icon(ActionIconName::Clear)
                    .tooltip(pb("clear"))
                    .compact()
                    .palette(p)
                    .on_click(move |_, window, cx| {
                        ent_c.update(cx, |v, cx| v.clear_filters(window, cx));
                    })
            });

        // Row 2: Coupled Decision type & Error type in one compact horizontal row
        let kinds = [
            (None, ds("any")),
            (Some(DecisionKind::Checker), rm("checker")),
            (Some(DecisionKind::CubeOffer), rm("cube_offer")),
            (Some(DecisionKind::CubeResponse), rm("cube_response")),
        ];
        let kind_row = ChoiceGroup::new("ds-kind-group")
            .label(ds("kind"))
            .selected_index(kinds.iter().position(|&(kind, _)| kind == self.draft.kind))
            .children(kinds.iter().map(|&(_, label)| label))
            .on_change(cx.listener(move |view, &index: &usize, _, cx| {
                let next_kind = kinds[index].0;
                view.draft.kind = next_kind;
                if let (Some(k), Some(mk)) = (next_kind, view.draft.mistake_kind)
                    && !kind_matches_mistake(k, mk)
                {
                    view.draft.mistake_kind = None;
                }
                cx.notify();
            }));

        let mistakes: Vec<_> = std::iter::once(None)
            .chain(ALL_MISTAKE_KINDS.iter().copied().map(Some))
            .collect();
        let mistake_row = ChoiceGroup::new("ds-mistake-group")
            .label(ds("mistake"))
            .selected_index(
                mistakes
                    .iter()
                    .position(|&kind| kind == self.draft.mistake_kind),
            )
            .children(mistakes.iter().map(|kind| {
                kind.map_or_else(|| ds("any"), |kind| mistake_kind_label(locale, kind))
            }))
            .on_change(cx.listener(move |view, &index: &usize, _, cx| {
                let next_mk = mistakes[index];
                view.draft.mistake_kind = next_mk;
                if let (Some(k), Some(mk)) = (view.draft.kind, next_mk)
                    && !kind_matches_mistake(k, mk)
                {
                    view.draft.kind = None;
                }
                cx.notify();
            }));

        let row2 = div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(14.0))
            .child(kind_row)
            .child(mistake_row);

        // Removable AppliedFilterChips strip
        let chips_source = self.applied_query.as_ref().unwrap_or(&self.draft);
        let chips = chips_source.build_chips(locale, &self.databases);
        let chip_strip = (!chips.is_empty()).then(|| {
            let ent_rm = ent.clone();
            let ent_clr = ent.clone();
            AppliedFilterChips::new("ds-applied-filter-chips", chips)
                .palette(p)
                .clear_all_label(pb("clear"))
                .on_remove(move |key, window, cx| {
                    ent_rm.update(cx, |v, cx| v.remove_filter_chip(key, window, cx));
                })
                .on_clear_all(move |window, cx| {
                    ent_clr.update(cx, |v, cx| v.clear_filters(window, cx));
                })
        });

        // Saved Decision Searches collapsible bar
        let saved_panel = self.saved_panel_open.then(|| {
            let mut list = div().h_flex().flex_wrap().items_center().gap(px(6.0));
            for saved in &self.saved_searches {
                let s_load = saved.clone();
                let s_id = saved.id;
                let s_ver = saved.version;
                let active = self.active_saved_search_id == Some(saved.id);
                let ent_l = ent.clone();
                let ent_d = ent.clone();
                list = list.child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(2.0))
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(if active { p.accent } else { p.border })
                        .bg(if active { p.selected } else { p.surface_alt })
                        .child(
                            gpui_kit::base::Button::new(SharedString::from(format!(
                                "ds-saved-load-{s_id}"
                            )))
                            .p_0()
                            .text_meta()
                            .text_color(if active { p.accent } else { p.text })
                            .cursor_pointer()
                            .on_click(move |_, window, cx| {
                                ent_l.update(cx, |v, cx| v.apply_saved_search(&s_load, window, cx));
                            })
                            .child(saved.name.clone()),
                        )
                        .child(
                            ActionButton::new(SharedString::from(format!("ds-saved-del-{s_id}")))
                                .icon(ActionIconName::Clear)
                                .tooltip(ds("deleteSearch"))
                                .compact()
                                .variant(ActionButtonVariant::Ghost)
                                .disabled(self.saved_busy)
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    ent_d
                                        .update(cx, |v, cx| v.delete_saved_search(s_id, s_ver, cx));
                                }),
                        ),
                );
            }
            let can_save = !self.saved_name_input.read(cx).value().trim().is_empty()
                && can_search
                && !self.saved_busy;
            let ent_save = ent.clone();
            let ent_upd = ent.clone();
            div()
                .id("ds-saved-searches-panel")
                .test_support()
                .v_flex()
                .gap(px(6.0))
                .pt(px(8.0))
                .border_t_1()
                .border_color(p.border)
                .when(!self.saved_searches.is_empty(), |d| d.child(list))
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div().w(px(200.0)).child(
                                Input::new(&self.saved_name_input).id("ds-saved-name-input"),
                            ),
                        )
                        .child(
                            ActionButton::new("ds-save-search-btn")
                                .icon(ActionIconName::Save)
                                .label(ds("saveSearch"))
                                .disabled(!can_save)
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    ent_save.update(cx, |v, cx| v.save_current_search(false, cx));
                                }),
                        )
                        .when(self.active_saved_search_id.is_some(), |r| {
                            r.child(
                                ActionButton::new("ds-update-search-btn")
                                    .label(ds("updateSearch"))
                                    .disabled(!can_save)
                                    .palette(p)
                                    .on_click(move |_, _, cx| {
                                        ent_upd.update(cx, |v, cx| v.save_current_search(true, cx));
                                    }),
                            )
                        }),
                )
        });

        // Expandable More Filters
        let more_panel = self.more_filters_open.then(|| {
            let db_row = database_scope_picker(
                "ds-database",
                &self.databases,
                self.draft.database_id,
                |v, db, cx| {
                    v.draft.database_id = db;
                    v.bootstrap_and_autosearch(cx);
                    cx.notify();
                },
                window,
                cx,
            );

            let labeled = |label: &'static str, group: ChoiceGroup| {
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(div().text_meta().text_color(p.muted).child(label))
                    .child(group)
            };
            let plan_row = labeled(
                ds("plan"),
                filter_radios(
                    "ds-plan-group",
                    ALL_GAME_PLANS,
                    self.draft.game_plan,
                    ds("any"),
                    |plan| game_plan_label(locale, plan).into(),
                    cx.listener(|view, &plan, _, cx| {
                        view.draft.game_plan = plan;
                        cx.notify();
                    }),
                ),
            );
            let theme_row = labeled(
                ds("theme"),
                filter_radios(
                    "ds-theme-group",
                    &CheckerTheme::ALL,
                    self.draft.theme,
                    ds("any"),
                    |theme| checker_theme_label(locale, theme).into(),
                    cx.listener(|view, &theme, _, cx| {
                        view.draft.theme = theme;
                        cx.notify();
                    }),
                ),
            );
            let note_row = labeled(
                ds("coachNote"),
                filter_radios(
                    "ds-coach-note-group",
                    &CoachNote::ALL,
                    self.draft.coach_note,
                    ds("any"),
                    |note| coach_note_label(locale, note).into(),
                    cx.listener(|view, &note, _, cx| {
                        view.draft.coach_note = note;
                        cx.notify();
                    }),
                ),
            );
            let score_sit_row = labeled(
                ds("scoreSituation"),
                filter_radios(
                    "ds-score-situation-group",
                    &ScoreSituation::ALL,
                    self.draft.score_situation,
                    ds("any"),
                    |sit| score_situation_label(locale, sit).into(),
                    cx.listener(|view, &sit, _, cx| {
                        view.draft.score_situation = sit;
                        cx.notify();
                    }),
                ),
            );
            let cube_stage_row = labeled(
                ds("cubeStage"),
                filter_radios(
                    "ds-cube-stage-group",
                    &CubeStage::ALL,
                    self.draft.cube_stage,
                    ds("any"),
                    |stage| cube_stage_label(locale, stage).into(),
                    cx.listener(|view, &stage, _, cx| {
                        view.draft.cube_stage = stage;
                        cx.notify();
                    }),
                ),
            );
            let periods: [&'static str; 3] = ["month", "quarter", "year"];
            let selected_period = self
                .draft
                .period
                .as_deref()
                .and_then(|cur| periods.iter().copied().find(|&p| p == cur));
            let period_row = labeled(
                ds("period"),
                filter_radios(
                    "ds-period-group",
                    &periods,
                    selected_period,
                    period_label(locale, "all"),
                    |per| period_label(locale, per).into(),
                    cx.listener(|view, &per: &Option<&'static str>, _, cx| {
                        view.draft.period = per.map(str::to_owned);
                        cx.notify();
                    }),
                ),
            );
            let crawford_row = labeled(
                ds("crawfordOnly"),
                filter_radios(
                    "ds-crawford-group",
                    &[true, false],
                    self.draft.crawford,
                    ds("any"),
                    |c| {
                        if c {
                            ds("crawfordYes")
                        } else {
                            ds("crawfordNo")
                        }
                        .into()
                    },
                    cx.listener(|view, &c, _, cx| {
                        view.draft.crawford = c;
                        cx.notify();
                    }),
                ),
            );
            let cube_val_row = labeled(
                ds("cubeValue"),
                filter_radios(
                    "ds-cube-value-group",
                    &[1, 2, 4, 8, 16, 32, 64],
                    self.draft.cube_value,
                    ds("any"),
                    |value| format_int(locale, i64::from(value)).into(),
                    cx.listener(|view, &value, _, cx| {
                        view.draft.cube_value = value;
                        cx.notify();
                    }),
                ),
            );
            let owner_row = labeled(
                ds("cubeOwner"),
                filter_radios(
                    "ds-cube-owner-group",
                    &[
                        CubeOwnerFilter::Own,
                        CubeOwnerFilter::Opponent,
                        CubeOwnerFilter::Centered,
                    ],
                    self.draft.cube_owner,
                    ds("any"),
                    |owner| {
                        ds(match owner {
                            CubeOwnerFilter::Own => "ownerSelf",
                            CubeOwnerFilter::Opponent => "ownerOpponent",
                            CubeOwnerFilter::Centered => "ownerCentered",
                        })
                        .into()
                    },
                    cx.listener(|view, &owner, _, cx| {
                        view.draft.cube_owner = owner;
                        cx.notify();
                    }),
                ),
            );

            div()
                .id("decision-more-filters")
                .test_support()
                .v_flex()
                .gap(px(6.0))
                .pt(px(8.0))
                .border_t_1()
                .border_color(p.border)
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.0))
                        .child(db_row)
                        .child(period_row)
                        .child(crawford_row)
                        .child(
                            Checkbox::new("ds-independent-only-chk")
                                .label(rm("independentOnly"))
                                .checked(self.draft.independent_only)
                                .on_change(cx.listener(|view, &checked, _, cx| {
                                    view.draft.independent_only = checked;
                                    cx.notify();
                                })),
                        ),
                )
                .child(plan_row)
                .child(theme_row)
                .child(note_row)
                .child(score_sit_row)
                .child(cube_stage_row)
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .items_end()
                        .gap(px(10.0))
                        .child(
                            div()
                                .v_flex()
                                .gap(px(2.0))
                                .child(div().text_meta().text_color(p.muted).child(ds("away")))
                                .child(
                                    div()
                                        .w(px(72.0))
                                        .child(Input::new(&self.away_input).id("ds-away-input")),
                                ),
                        )
                        .child(
                            div()
                                .v_flex()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_meta()
                                        .text_color(p.muted)
                                        .child(ds("opponentAway")),
                                )
                                .child(div().w(px(72.0)).child(
                                    Input::new(&self.opponent_away_input).id("ds-opp-away-input"),
                                )),
                        )
                        .child(cube_val_row)
                        .child(owner_row),
                )
        });

        div()
            .v_flex()
            .flex_shrink_0()
            .gap(px(6.0))
            .p(px(8.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(row1)
            .child(row2)
            .when_some(chip_strip, |this, strip| this.child(strip))
            .when_some(saved_panel, |this, panel| this.child(panel))
            .when_some(more_panel, |this, panel| this.child(panel))
    }

    fn render_table(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ent = cx.entity();
        let ds = |k: &'static str| I18n::t(locale, "decision-search", k);
        let lib = |k: &'static str| I18n::t(locale, "library", k);
        let pb = |k: &'static str| I18n::t(locale, "position-browser", k);

        let selected_count = self.selected_keys.len();
        let eligible = if selected_count == 0 {
            self.items.iter().filter(|h| h.practicable).count()
        } else {
            self.selected_hit_cache
                .values()
                .filter(|h| h.practicable)
                .count()
        };
        let practicable_count = eligible.min(MAX_PRACTICE_ERRORS);
        let off_page = selected_count.saturating_sub(
            self.items
                .iter()
                .filter(|h| self.selected_hit_cache.contains_key(&h.ref_key()))
                .count(),
        );
        let deck_refs = self.selected_or_page_refs();
        let practice_label = if selected_count > 0 {
            I18n::format(
                locale,
                "decision-search",
                "practiceSelected",
                &[("count", Param::from(practicable_count as i64))],
            )
        } else {
            ds("practice").to_owned()
        };
        let add_deck_label = if selected_count > 0 {
            I18n::format(
                locale,
                "decision-search",
                "addSelected",
                &[("count", Param::from(deck_refs.len() as i64))],
            )
        } else {
            ds("addPage").to_owned()
        };

        let toolbar = div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .when(
                        self.applied_query.is_some() && !self.loading && self.error.is_none(),
                        |el| {
                            el.child(div().text_label().tabular_nums().text_color(p.muted).child(
                                I18n::format(
                                    locale,
                                    "decision-search",
                                    "found",
                                    &[("count", Param::from(self.total as i64))],
                                ),
                            ))
                        },
                    )
                    .when(selected_count > 0, |el| {
                        el.child(div().text_meta().text_color(p.muted).child(format!(
                            "{selected_count}/{POSITION_SELECTION_LIMIT} · {off_page} {}",
                            pb("offPage")
                        )))
                    })
                    .when(eligible > MAX_PRACTICE_ERRORS, |el| {
                        el.child(div().text_meta().text_color(p.muted).child(format!(
                            "{} {MAX_PRACTICE_ERRORS}/{eligible}",
                            pb("practiceFirst")
                        )))
                    })
                    .child({
                        let ent_pr = ent.clone();
                        ActionButton::new("ds-practice-page-btn")
                            .icon(ActionIconName::Cards)
                            .label(practice_label)
                            .tooltip(ds("practiceHint"))
                            .disabled(practicable_count == 0)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_pr.update(cx, |v, cx| v.open_practice_modal(window, cx));
                            })
                    })
                    .child({
                        let ent_ad = ent.clone();
                        let refs = deck_refs;
                        ActionButton::new("ds-add-page-deck-btn")
                            .icon(ActionIconName::Deck)
                            .label(add_deck_label)
                            .tooltip(ds("addPageHint"))
                            .disabled(refs.is_empty())
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_ad.update(cx, |v, cx| {
                                    v.open_add_to_deck_dialog(refs.clone(), window, cx);
                                });
                            })
                    })
                    .when(selected_count > 0, |row| {
                        let ent_cs = ent.clone();
                        row.child(
                            ActionButton::new("ds-clear-selection-btn")
                                .label(pb("clearSelection"))
                                .variant(ActionButtonVariant::Ghost)
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    ent_cs.update(cx, |v, cx| v.clear_selection(cx));
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .child({
                        let ent_cp = ent.clone();
                        crate::ui::panel_toggle(
                            "ds-column-picker-btn",
                            lib("columns"),
                            Some(ActionIconName::Settings),
                            self.column_picker_open,
                        )
                        .on_click(move |_, _, cx| {
                            ent_cp.update(cx, |v, cx| {
                                v.column_picker_open = !v.column_picker_open;
                                cx.notify();
                            });
                        })
                    })
                    .child({
                        let ent_rw = ent.clone();
                        ActionButton::new("ds-reset-widths-btn")
                            .icon(ActionIconName::Reset)
                            .tooltip(lib("resetColumnWidths"))
                            .compact()
                            .disabled(!self.table_layout.has_custom_widths())
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent_rw.update(cx, |v, cx| {
                                    v.table_layout.reset_widths();
                                    v.persist_table_preferences(cx);
                                    v.sync_table(cx);
                                    cx.notify();
                                });
                            })
                    }),
            );

        let col_picker = self.column_picker_open.then(|| {
            let mut row = div()
                .h_flex()
                .flex_wrap()
                .gap(px(6.0))
                .p(px(8.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface_alt);
            for &col in DecisionTableColumn::ALL {
                let shown = self.table_layout.visible_columns.contains(&col);
                row = row.child(
                    Checkbox::new(SharedString::from(format!("ds-col-opt-{}", col.id())))
                        .label(ds(col.id()))
                        .checked(shown)
                        .disabled(shown && self.table_layout.visible_columns.len() == 1)
                        .on_change(cx.listener(move |view, &visible, _, cx| {
                            if view.table_layout.toggle_column(col, visible) {
                                view.persist_table_preferences(cx);
                                view.sync_table(cx);
                                cx.notify();
                            }
                        })),
                );
            }
            row.child({
                let ent_all = ent.clone();
                ActionButton::new("ds-col-show-all")
                    .label(lib("showAllColumns"))
                    .variant(ActionButtonVariant::Ghost)
                    .palette(p)
                    .on_click(move |_, _, cx| {
                        ent_all.update(cx, |v, cx| {
                            v.table_layout.show_all();
                            v.persist_table_preferences(cx);
                            v.sync_table(cx);
                            cx.notify();
                        });
                    })
            })
        });

        let last_page = self.total.div_ceil(self.page_size).max(1);
        let ent_pg = ent.clone();

        let mut container = div()
            .id("decision-search-table-focus")
            .role(gpui_kit::accesskit::Role::Grid)
            .aria_label(ds("title"))
            .v_flex()
            .gap(px(6.0))
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .h_full()
            .rounded(px(8.0))
            .border_1()
            .border_color(gpui_kit::hsla(0.0, 0.0, 0.0, 0.0))
            .track_focus(&self.focus_handle.clone().tab_stop(true))
            .tab_index(0)
            .focus_visible(move |s| s.border_2().border_color(p.accent))
            .on_key_down(cx.listener(Self::handle_table_key_down))
            .child(toolbar)
            .when_some(col_picker, |this, picker| this.child(picker));

        if let Some(msg) = self.deck_outcome_banner.clone() {
            let ent_d = ent.clone();
            container = container.child(
                StatusBanner::new("ds-deck-outcome-banner", BannerKind::Success, msg)
                    .palette(p)
                    .on_dismiss(move |_, _, cx| {
                        ent_d.update(cx, |v, cx| {
                            v.deck_outcome_banner = None;
                            cx.notify();
                        });
                    }),
            );
        }

        if let Some(err) = self.error.clone() {
            let ent_r = ent.clone();
            container = container.child(
                StatusBanner::new("ds-load-error", BannerKind::Error, err)
                    .palette(p)
                    .on_retry(
                        I18n::t(locale, "recurring-mistakes", "retry"),
                        move |_, _, cx| {
                            ent_r.update(cx, |v, cx| {
                                if v.initialized {
                                    v.execute_search(cx);
                                } else {
                                    v.bootstrap_and_autosearch(cx);
                                }
                            });
                        },
                    ),
            );
        }

        if self.error.is_some() {
            return container;
        }
        if self.loading || self.metadata_task.is_some() {
            container = container.child(div().text_meta().text_color(p.muted).child(ds("loading")));
            if self.items.is_empty() {
                return container;
            }
        }
        if self.items.is_empty() {
            let desc = if self.applied_query.is_none() {
                if self.draft.player.is_empty() {
                    ds("choosePlayer").to_string()
                } else {
                    I18n::format(
                        locale,
                        "decision-search",
                        "idle",
                        &[
                            ("action", Param::from(ds("search"))),
                            ("player", Param::from(self.draft.player.as_str())),
                        ],
                    )
                }
            } else {
                ds("empty").to_string()
            };
            container = container.child(
                EmptyState::new("decision-search-empty", ds("title"), desc)
                    .icon(ActionIconName::Search)
                    .palette(p),
            );
        } else {
            container = container.child(self.table_host.clone()).child(
                div()
                    .h_flex()
                    .flex_shrink_0()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(rows_per_page(
                        "decision-search-page-size",
                        self.page_size,
                        p,
                        cx,
                        cx.listener(|view, &size, _, cx| {
                            view.page_size = size;
                            save_page_size("decision-search", size, cx);
                            view.table_state
                                .update(cx, |table, cx| table.scroll_to_row(0, cx));
                            view.go_to_page(1, cx);
                        }),
                    ))
                    .when(last_page > 1, |footer| {
                        footer.child(
                            NumberedSearchPagination::new(
                                "decision-search-pagination",
                                self.page,
                                last_page,
                            )
                            .disabled(self.loading)
                            .palette(p)
                            .on_select(move |target, _, cx| {
                                ent_pg.update(cx, |v, cx| v.go_to_page(target, cx));
                            }),
                        )
                    }),
            );
        }

        container
    }

    fn render_preview_pane(
        &self,
        window: &Window,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ds = |k: &'static str| I18n::t(locale, "decision-search", k);
        let pb = |k: &'static str| I18n::t(locale, "position-browser", k);
        let pi = |k: &'static str| I18n::t(locale, "player-insights", k);
        let ent = cx.entity();
        let preview_w = super::pane_width(self.splitter.width, window);

        let Some(hit) = self.active_preview() else {
            return div()
                .id("decision-preview-empty")
                .w(preview_w)
                .flex_shrink_0()
                .h_full()
                .p(px(14.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface)
                .child(div().text_body().text_color(p.muted).child(ds("preview")))
                .into_any_element();
        };

        let hit_open = hit.clone();
        let hit_ref = hit.reference.clone();
        let hit_pos = hit.position.clone();
        let hit_match_name = format!("{} – {}", hit.players[0], hit.players[1]);
        let white_name = hit.players[0].clone();
        let black_name = hit.players[1].clone();
        let ent_open = ent.clone();
        let ent_deck = ent.clone();
        let ent_bm = ent.clone();
        let ent_sim = ent.clone();
        let ent_edit = ent.clone();
        let ent_white = ent.clone();
        let ent_black = ent.clone();
        let ent_mode = ent.clone();
        let ent_bp = ent.clone();

        let offered_by = (hit.kind == "cube_response")
            .then(|| 1usize.saturating_sub(usize::try_from(hit.position.player).unwrap_or(0)));
        let cube_line = format_cube_context_line(
            locale,
            &hit.position.gnubg_match_id,
            [hit.players[0].as_str(), hit.players[1].as_str()],
            offered_by,
            true,
        );
        let sev = SeverityStyle::resolve(self.error_thresholds.classify(hit.equity_loss), &p);
        let hidden = self.blind && !self.revealed;
        let (resolved_theme, resolved_notes) = (self.coaching.0, &self.coaching.1);

        let is_checker_preview = hit.kind == "checker" && hit.position.dice.len() >= 2;
        let show_best_played_toggle = is_checker_preview && hit.best != hit.played;

        let explanation_view = self.explanation.as_ref().filter(|_| !hidden).map(|expl| {
            MoveExplanationView::from_explanation(
                "ds-preview-explanation",
                &hit.best,
                &hit.played,
                expl,
                None,
                None,
            )
            .palette(p)
        });
        let kind_label = match hit.mistake_kind.filter(|_| !hidden) {
            Some(mk) => mistake_kind_label(locale, mk),
            None => decision_kind_label(locale, &hit.kind),
        };
        let played_date_suffix = hit
            .played_on
            .as_deref()
            .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
            .map(|d| format!(" · {}", neondojo_i18n::format_naive_date_medium(locale, d)))
            .unwrap_or_default();

        // Unified inspector order: Header -> Board (+ controls) -> Single-row actions -> Metrics / Pills / MoveExplanation
        div()
            .id("decision-search-preview-pane")
            .test_support()
            .v_flex()
            .gap(px(8.0))
            .w(preview_w)
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .p(px(12.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            // 1. Header
            .child(
                div()
                    .v_flex()
                    .gap(px(2.0))
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(4.0))
                            .flex_wrap()
                            .text_panel()
                            .text_color(p.text)
                            .child(
                                gpui_kit::base::Button::new("decision-preview-white-player")
                                    .p_0()
                                    .text_panel()
                                    .text_color(p.text)
                                    .cursor_pointer()
                                    .hover(move |s| s.text_color(p.accent))
                                    .on_click(move |_, _, cx| {
                                        let name = white_name.clone();
                                        ent_white.update(cx, |_, cx| {
                                            open_player_by_name(name, None, false, cx);
                                        });
                                    })
                                    .child(hit.players[0].clone()),
                            )
                            .child(div().text_color(p.muted).child("–"))
                            .child(
                                gpui_kit::base::Button::new("decision-preview-black-player")
                                    .p_0()
                                    .text_panel()
                                    .text_color(p.text)
                                    .cursor_pointer()
                                    .hover(move |s| s.text_color(p.accent))
                                    .on_click(move |_, _, cx| {
                                        let name = black_name.clone();
                                        ent_black.update(cx, |_, cx| {
                                            open_player_by_name(name, None, false, cx);
                                        });
                                    })
                                    .child(hit.players[1].clone()),
                            ),
                    )
                    .child(div().text_meta().text_color(p.muted).child(format!(
                        "{} {}.{} · {kind_label}{played_date_suffix}",
                        ds("move"),
                        hit.reference.game_no,
                        hit.reference.decision_no
                    ))),
            )
            // 2. Board + Interactive Played/Best & Initial/Arrows/Final Controls
            .child(
                div()
                    .w_full()
                    .h(super::board_height(f32::from(preview_w), window))
                    .flex_shrink_0()
                    .child(self.preview_board.clone()),
            )
            .when(hidden, |el| {
                el.child(
                    ActionButton::new("decision-reveal")
                        .label(pb("revealOne"))
                        .palette(p)
                        .on_click(move |_, _, cx| {
                            ent.update(cx, |v, cx| {
                                v.revealed = true;
                                v.update_board(cx);
                                cx.notify();
                            })
                        }),
                )
            })
            .when(is_checker_preview && !hidden, |pane| {
                pane.child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            PreviewBoardControls::new(
                                "ds-preview-board-controls",
                                self.preview_mode,
                            )
                            .palette(p)
                            .on_mode(move |mode, _, cx| {
                                ent_mode.update(cx, |v, cx| {
                                    v.preview_mode = mode;
                                    v.update_board(cx);
                                    cx.notify();
                                });
                            }),
                        )
                        .when(show_best_played_toggle, |row| {
                            row.child(
                                ChoiceGroup::new("ds-preview-best-played")
                                    .selected_index(Some(usize::from(self.preview_show_played)))
                                    .child(ds("best"))
                                    .child(ds("played"))
                                    .on_change(move |&idx, _, cx| {
                                        ent_bp.update(cx, |v, cx| {
                                            v.preview_show_played = idx == 1;
                                            v.update_board(cx);
                                            cx.notify();
                                        });
                                    }),
                            )
                        })
                        .when(self.previews.after.is_some(), |row| {
                            row.child(
                                Checkbox::new("ds-highlight-changes")
                                    .label(pb("pointChanges"))
                                    .checked(self.highlight_changes)
                                    .on_change(cx.listener(|v, &checked, _, cx| {
                                        v.highlight_changes = checked;
                                        v.update_board(cx);
                                        cx.notify();
                                    })),
                            )
                        }),
                )
            })
            // 3. Compact single-row action bar
            .when(hit.is_openable(), |this| {
                this.child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            ActionButton::new("ds-preview-open-analysis")
                                .icon(ActionIconName::Analysis)
                                .label(ds("openAnalysis"))
                                .primary()
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    ent_open
                                        .update(cx, |v, cx| v.open_hit_in_analysis(&hit_open, cx));
                                }),
                        )
                        .when(hit.has_position(), |row| {
                            let owner = ent_bm.clone();
                            let activate = move |cx: &mut App| {
                                owner.update(cx, |v, cx| v.toggle_preview_bookmark(cx))
                            };
                            if let Some(saved) = self.preview_bookmarked {
                                let key = if saved { "remove" } else { "save" };
                                row.child(
                                    ActionButton::new("ds-preview-bookmark")
                                        .icon(if saved {
                                            ActionIconName::Unbookmark
                                        } else {
                                            ActionIconName::Bookmark
                                        })
                                        .tooltip(I18n::t(locale, "position-bookmark", key))
                                        .compact()
                                        .disabled(
                                            self.bookmark_busy || self.bookmark_read.is_some(),
                                        )
                                        .palette(p)
                                        .on_click(move |_, _, cx| activate(cx)),
                                )
                            } else {
                                let loading = self.bookmark_read.is_some();
                                row.child(
                                    ActionButton::new("ds-preview-bookmark")
                                        .icon(ActionIconName::Bookmark)
                                        .tooltip(I18n::t(
                                            locale,
                                            "position-bookmark",
                                            if loading { "loading" } else { "loadError" },
                                        ))
                                        .compact()
                                        .disabled(loading || self.bookmark_busy)
                                        .palette(p)
                                        .on_click(move |_, _, cx| activate(cx)),
                                )
                            }
                        })
                        .child(
                            ActionButton::new("ds-preview-add-deck")
                                .icon(ActionIconName::Deck)
                                .tooltip(pb("addToDeck"))
                                .compact()
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    ent_deck.update(cx, |v, cx| {
                                        v.open_add_to_deck_dialog(
                                            vec![hit_ref.clone()],
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        )
                        .when(hit.has_position(), |row| {
                            let pos_sim = hit_pos.clone();
                            let match_sim = hit_match_name.clone();
                            let pos_edit_id = hit_pos.id;
                            row.child(
                                ActionButton::new("ds-preview-find-similar")
                                    .icon(ActionIconName::Similar)
                                    .tooltip(pb("findSimilar"))
                                    .compact()
                                    .palette(p)
                                    .on_click(move |_, _, cx| {
                                        ent_sim.update(cx, |_, cx| {
                                            cx.emit(DecisionSearchEvent::FindSimilar {
                                                position: pos_sim.clone(),
                                                match_name: match_sim.clone(),
                                            });
                                        });
                                    }),
                            )
                            .child(
                                ActionButton::new("ds-preview-edit-position")
                                    .icon(ActionIconName::Edit)
                                    .tooltip(I18n::t(locale, "position-editor", "edit"))
                                    .compact()
                                    .palette(p)
                                    .on_click(move |_, window, cx| {
                                        ent_edit.update(cx, |v, cx| {
                                            v.open_position_editor(pos_edit_id, window, cx);
                                        });
                                    }),
                            )
                        }),
                )
            })
            // 4. Context, Metrics, Game plan / Theme / Coach-note pills, MoveExplanation
            .child(div().text_meta().text_color(p.muted).child(cube_line))
            .child(div().text_meta().text_color(p.muted).child(format!(
                "{} · {}",
                if hit.reference.imported_analysis_id.is_some() {
                    pb("sourceImported")
                } else {
                    pb("sourceLocal")
                },
                super::decision_grid::source_with_depth(
                    hit,
                    &crate::review::clean_engine_label(&hit.engine)
                )
            )))
            .when(!hidden, |el| {
                el.child(
                    div()
                        .id("decision-details")
                        .v_flex()
                        .flex_1()
                        .min_h(px(88.))
                        .gap(px(6.))
                        .overflow_y_scroll()
                        .child(
                            div()
                                .h_flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .text_body()
                                .text_color(p.text)
                                .child(format!(
                                    "{}: {} · {}: {}",
                                    ds("played"),
                                    localize_decision(locale, &hit.played),
                                    ds("best"),
                                    localize_decision(locale, &hit.best)
                                ))
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(sev.bg)
                                        .text_label()
                                        .tabular_nums()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(sev.fg)
                                        .child(format!(
                                            "{}: {}",
                                            ds("loss"),
                                            format_decimal(locale, hit.equity_loss, 3, 3)
                                        )),
                                ),
                        )
                        .child({
                            let mut pills = div()
                                .id("ds-preview-theme-pills")
                                .h_flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(p.border)
                                        .bg(p.surface_alt)
                                        .text_meta()
                                        .text_color(p.text)
                                        .child(game_plan_label(locale, hit.game_plan)),
                                );
                            if let Some(theme) = resolved_theme {
                                pills = pills.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(p.accent)
                                        .bg(p.selected)
                                        .text_meta()
                                        .text_color(p.accent)
                                        .child(format!(
                                            "{}: {}",
                                            pi("theme"),
                                            checker_theme_label(locale, theme)
                                        )),
                                );
                            }
                            for note in resolved_notes {
                                pills = pills.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(p.surface_alt)
                                        .border_1()
                                        .border_color(p.control_border)
                                        .text_meta()
                                        .text_color(p.muted)
                                        .child(coach_note_label(locale, *note)),
                                );
                            }
                            pills
                        })
                        .when_some(self.explanation.as_ref(), |el, ex| {
                            el.child(super::comparison::move_facts(
                                ex,
                                self.previews.after.as_ref(),
                                locale,
                                p,
                            ))
                        })
                        .when_some(explanation_view, |this, expl| this.child(expl)),
                )
            })
            .into_any_element()
    }
}

impl Focusable for DecisionSearchView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for DecisionSearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.draft.min_loss.is_none() {
            let inherited = self.error_thresholds.error.to_string();
            if self.min_loss_input.read(cx).canonical_value() != inherited {
                self.min_loss_input.update(cx, |input, cx| {
                    input.set_canonical_value(&inherited, window, cx)
                });
            }
        }
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);

        div()
            .id("decision-search-workspace")
            .test_support()
            .v_flex()
            .gap(px(8.0))
            .size_full()
            .min_h(px(0.0))
            .on_mouse_move(cx.listener(|v, ev: &MouseMoveEvent, _, cx| {
                if v.splitter.on_mouse_move(ev, cx) {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _: &MouseUpEvent, _, cx| {
                    if v.splitter.on_mouse_up(cx) {
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .id("decision-search-filters-scroll")
                    .test_support()
                    .flex_shrink_0()
                    .max_h(window.viewport_size().height * 0.5)
                    .overflow_y_scroll()
                    .child(self.render_filter_bar(p, locale, window, cx)),
            )
            .child(
                div()
                    .h_flex()
                    .items_stretch()
                    .gap(px(4.0))
                    .w_full()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .child(self.render_table(p, locale, cx))
                    .child(self.splitter.render_handle(
                        "decision-preview-splitter",
                        p,
                        locale,
                        |v| &mut v.splitter,
                        cx,
                    ))
                    .child(self.render_preview_pane(window, p, locale, cx)),
            )
    }
}

pub(super) fn decision_kind_label(locale: Locale, kind: &str) -> &'static str {
    let key = match kind {
        "cube_offer" => "cube_offer",
        "cube_response" => "cube_response",
        _ => "checker",
    };
    I18n::t(locale, "recurring-mistakes", key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;

    #[test]
    fn saved_search_keeps_an_explicitly_cleared_minimum() {
        let draft = DecisionFilterDraft {
            min_loss: Some(String::new()),
            max_loss: "0.01".into(),
            ..Default::default()
        };
        let saved = draft
            .to_saved_definition(0.02, LossDirection::Desc)
            .unwrap();
        let restored = DecisionFilterDraft::from_saved(&saved);
        let query = restored.to_query(0.02, LossDirection::Desc, 1, 50).unwrap();
        assert_eq!(query.min_loss, None);
        assert_eq!(query.max_loss, Some(0.01));
    }

    #[gpui_kit::test]
    fn player_follows_my_profile_until_one_is_picked(cx: &mut gpui_kit::TestAppContext) {
        let (_, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            gpui_kit::open_window(Default::default(), cx, |window, cx| {
                cx.new(|cx| DecisionSearchView::new(window, cx))
            })
            .unwrap()
        });
        fn my_profile(
            view: &mut DecisionSearchView,
            name: Option<&str>,
            cx: &mut Context<DecisionSearchView>,
        ) {
            let players = ["Alice", "Bob", "Carol"].map(str::to_owned).to_vec();
            view.apply_players(players, name.map(str::to_owned), cx);
        }
        let applied = |view: &DecisionSearchView| {
            view.applied_query
                .as_ref()
                .map(|query| query.player.clone())
        };
        cx.update(|cx| {
            view.update(cx, |view, cx| {
                my_profile(view, None, cx);
                assert_eq!(applied(view), None);
                my_profile(view, Some("Alice"), cx);
                assert_eq!(applied(view).as_deref(), Some("Alice"));

                // Filters that were not searched yet stay in the draft.
                view.draft.kind = Some(DecisionKind::CubeResponse);
                view.page = 3;
                my_profile(view, Some("Bob"), cx);
                assert_eq!(view.draft.player, "Bob");
                assert_eq!(applied(view).as_deref(), Some("Bob"));
                assert_eq!(view.applied_query.as_ref().unwrap().kind, None);
                assert_eq!(view.draft.kind, Some(DecisionKind::CubeResponse));
                assert_eq!(view.page, 1);

                // A search across all players is a choice of its own.
                view.draft.player.clear();
                view.submit_search(cx);
                my_profile(view, Some("Alice"), cx);
                assert_eq!(applied(view).as_deref(), Some(""));

                view.player_manually_chosen = true;
                view.draft.player = "Carol".into();
                view.submit_search(cx);
                my_profile(view, Some("Alice"), cx);
                assert_eq!(view.draft.player, "Carol");
                assert_eq!(applied(view).as_deref(), Some("Carol"));
            });
        });
    }

    #[gpui_kit::test]
    fn decision_filter_radios_apply_together_on_search(cx: &mut gpui_kit::TestAppContext) {
        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            gpui_kit::open_window(Default::default(), cx, |window, cx| {
                cx.new(|cx| {
                    let mut view = DecisionSearchView::new(window, cx);
                    view.player_picker.set_players(vec!["Alice".into()]);
                    view
                })
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let kind = "ds-kind-group";
            let mistake = "ds-mistake-group";
            for group in [kind, mistake] {
                assert_eq!(
                    window.within(group).find_by_label("Any").checked(),
                    Some(true)
                );
            }
            // Empty player now allows searching across all players!
            window.click("ds-search-submit", cx);
            assert_eq!(
                view.read(cx)
                    .applied_query
                    .as_ref()
                    .map(|q| q.player.as_str()),
                Some("")
            );

            view.update(cx, |view, cx| {
                view.applied_query = None;
                view.draft.player = "Alice".into();
                cx.notify();
            });
            window.within(kind).click(3usize, cx);
            window.within(mistake).click(4usize, cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(kind).find_by_label("Cube response").checked(),
                Some(true)
            );
            assert_eq!(
                window.within(mistake).find_by_label("Wrong take").checked(),
                Some(true)
            );
            assert!(view.read(cx).applied_query.is_none());

            let plan = "ds-plan-group";
            let cube = "ds-cube-value-group";
            let owner = "ds-cube-owner-group";
            window.click("ds-more-filters-btn", cx);
            window.render_frame(cx);
            for (group, count) in [(plan, 7), (cube, 8), (owner, 4)] {
                assert_eq!(
                    window
                        .within(group)
                        .find_all_by_role(gpui_kit::Role::RadioButton)
                        .len(),
                    count
                );
                assert_eq!(
                    window.within(group).find_by_label("Any").checked(),
                    Some(true)
                );
            }
            window.within(plan).click(6usize, cx);
            window.within(cube).click(7usize, cx);
            window.within(owner).click(3usize, cx);
            window.click("ds-more-filters-btn", cx);
            window.render_frame(cx);
            assert!(window.try_find("decision-more-filters").is_none());
            assert!(view.read(cx).applied_query.is_none());
            window.click("ds-search-submit", cx);
            window.within(mistake).click(0usize, cx);
            let applied = view.read(cx).applied_query.as_ref().unwrap();
            assert_eq!(applied.kind, Some(DecisionKind::CubeResponse));
            assert_eq!(applied.mistake_kind, Some(MistakeKind::WrongTake));
            assert!(view.read(cx).draft.mistake_kind.is_none());
            assert_eq!(applied.game_plan, Some(GamePlan::Anchoring));
            assert_eq!(applied.cube_value, Some(64));
            assert_eq!(applied.cube_owner, Some(CubeOwnerFilter::Centered));
            window.click("ds-more-filters-btn", cx);
            window.render_frame(cx);
            for (group, label) in [(plan, "Anchoring"), (cube, "64"), (owner, "Centered")] {
                assert_eq!(
                    window.within(group).find_by_label(label).checked(),
                    Some(true)
                );
            }
            window.within(owner).click(0usize, cx);
            assert!(view.read(cx).draft.cube_owner.is_none());
            assert_eq!(
                view.read(cx).applied_query.as_ref().unwrap().cube_owner,
                Some(CubeOwnerFilter::Centered)
            );

            window.click("ds-clear-btn", cx);
            window.render_frame(cx);
            for group in [kind, mistake, plan, cube, owner] {
                assert_eq!(
                    window.within(group).find_by_label("Any").checked(),
                    Some(true)
                );
            }
            let cleared = view.read(cx).applied_query.as_ref().unwrap();
            assert_eq!(cleared.player, "Alice");
            assert!(cleared.kind.is_none() && cleared.mistake_kind.is_none());
            assert!(
                cleared.game_plan.is_none()
                    && cleared.cube_value.is_none()
                    && cleared.cube_owner.is_none()
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn apply_preset_preserves_all_insights_fields_and_renders_chips(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let db_id = Uuid::new_v4();
        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            gpui_kit::open_window(Default::default(), cx, |window, cx| {
                cx.new(|cx| DecisionSearchView::new(window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            use neondojo::player_insights::{InsightPlayer, MatchFormatFilter, PlayerStatsQuery};
            let scope = PlayerStatsQuery {
                format: MatchFormatFilter::ExactLength(7),
                last_n_matches: Some(25),
                opponent: Some(Uuid::new_v4()),
                ..PlayerStatsQuery::new(InsightPlayer::Virtual(Uuid::new_v4()))
            };
            let preset = DecisionSearchPreset {
                report: Some(scope),
                player_name: Some("Alice".into()),
                database_id: Some(db_id),
                kind: Some(DecisionKind::Checker),
                mistake_kind: Some(MistakeKind::Checker),
                game_plan: Some(GamePlan::Racing),
                checker_theme: Some(CheckerTheme::Bearoff),
                coach_note: Some(CoachNote::MissedLooseHit),
                cube_error: None,
                independent_only: Some(true),
                period: Some("quarter".into()),
                min_loss: Some(0.05),
                score_situation: Some(ScoreSituation::GammonGo),
                ..Default::default()
            };
            view.update(cx, |v, cx| v.apply_preset(preset, window, cx));
            let draft = view.read(cx).draft().clone();
            assert_eq!(draft.player, "Alice");
            assert_eq!(draft.database_id, Some(db_id));
            assert_eq!(draft.kind, Some(DecisionKind::Checker));
            assert_eq!(draft.mistake_kind, Some(MistakeKind::Checker));
            assert_eq!(draft.game_plan, Some(GamePlan::Racing));
            assert_eq!(draft.theme, Some(CheckerTheme::Bearoff));
            assert_eq!(draft.coach_note, Some(CoachNote::MissedLooseHit));
            assert_eq!(draft.score_situation, Some(ScoreSituation::GammonGo));
            assert!(draft.independent_only);
            assert_eq!(draft.period.as_deref(), Some("quarter"));
            assert_eq!(draft.min_loss.as_deref(), Some("0.05"));

            let query = draft
                .to_query(0.02, LossDirection::Desc, 1, 50)
                .expect("valid query");
            assert_eq!(query.player.as_deref(), Some("Alice"));
            let report = query.report.unwrap();
            assert_eq!(report.player, scope.player);
            assert_eq!(report.format, scope.format);
            assert_eq!(report.opponent, scope.opponent);
            assert_eq!(report.last_n_matches, Some(25));
            assert_eq!(report.database_id, Some(db_id));
            assert_eq!(report.since, query.played_from);
            assert_eq!(query.theme, Some(CheckerTheme::Bearoff));
            assert_eq!(query.coach_note, Some(CoachNote::MissedLooseHit));
            assert_eq!(query.score_situation, Some(ScoreSituation::GammonGo));
            assert_eq!(query.independent_only, Some(true));
            assert!(query.played_from.is_some());

            window.render_frame(cx);
            assert!(window.try_find("ds-applied-filter-chips").is_some());
        })
        .unwrap();
    }
}
