//! Study → Reports & AI Assessment sub-tab:
//! - Cursor-paginated report archive grouping money games into durable session cards
//! - 2-tab point-match report (`AI Assessment` + `Decisions & Attempts`, `Escape` closes)
//! - `PlayLearningReview`: first-attempt PR, keyboard-navigable decisions, attempt history
//! - `MatchAssessmentPanel`: subscribed to `facade.subscribe_assessment_updates()`,
//!   rendering **structured JSON sections** (NEVER Markdown or WebView!) with clickable
//!   `game.decision` ref chips opening archived board preview + `Open in Analysis`.

use super::common::{
    UiAction, UiCallback, UiCallback3, cube_eval_to_view_data, engine_display_name,
    play_mode_str_label, position_to_board_position, preview_for_notation, topic_name_label,
};
use crate::i18n::current_locale;
use crate::review::cube_details::CubeDecisionDetailsView;
use crate::review::move_explanation::{MoveExplanationView, explain_checker_plays};
use crate::review::preview_controls::PreviewBoardControls;
use crate::review::severity::SeverityStyle;
use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, EmptyState, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::table::{
    self,
    ColumnWidth::{Fill, Fixed},
};
use crate::ui::text_nav::{TextNavBar, TextNavDensity, TextNavItem};
use gpui_kit::{
    App, ClickEvent, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, base::StyledExt,
    component::tooltip::Tooltip, div, prelude::FluentBuilder, px, uniform_list,
};
use neondojo::match_analysis::Decision;
use neondojo::match_assessment::{
    AssessmentState, AssessmentStatus, Availability, Failure, ReasoningEffort,
};
use neondojo::model::Position;
use neondojo::play::{PlayHistorySnapshots, PlayReview, PlaySession};
use neondojo::study::StudyReportSummary;
use neondojo_board::{BoardView, BoardViewMode};
use neondojo_i18n::{
    I18n, format_datetime_short_local, format_decimal, format_ply, format_pr, localize_decision,
};
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

/// Grouped entry in the Study Reports archive (either a money-game session card
/// or a contiguous block of point-match rows).
#[derive(Clone)]
pub enum StudyReportGroup<'a> {
    MoneySession {
        session_id: Uuid,
        reports: Vec<&'a StudyReportSummary>,
    },
    PointMatches {
        id: Uuid,
        reports: Vec<&'a StudyReportSummary>,
    },
}

/// Groups money games (`match_length == 0`) by durable `session_id` (sorted by
/// `game_no` ascending) while keeping point matches individual.
pub fn group_study_reports<'a>(reports: &'a [StudyReportSummary]) -> Vec<StudyReportGroup<'a>> {
    let refs: Vec<&'a StudyReportSummary> = reports.iter().collect();
    group_study_report_refs(&refs)
}

pub fn group_study_report_refs<'a>(
    reports: &[&'a StudyReportSummary],
) -> Vec<StudyReportGroup<'a>> {
    let mut groups: Vec<StudyReportGroup<'a>> = Vec::new();
    let mut money_idx: HashMap<Uuid, usize> = HashMap::new();

    for &report in reports {
        if report.match_length == 0 {
            if let Some(&idx) = money_idx.get(&report.session_id) {
                if let StudyReportGroup::MoneySession { reports: list, .. } = &mut groups[idx] {
                    list.push(report);
                }
            } else {
                let idx = groups.len();
                money_idx.insert(report.session_id, idx);
                groups.push(StudyReportGroup::MoneySession {
                    session_id: report.session_id,
                    reports: vec![report],
                });
            }
        } else if let Some(StudyReportGroup::PointMatches { reports: list, .. }) = groups.last_mut()
        {
            list.push(report);
        } else {
            groups.push(StudyReportGroup::PointMatches {
                id: report.id,
                reports: vec![report],
            });
        }
    }

    for group in &mut groups {
        if let StudyReportGroup::MoneySession { reports: list, .. } = group {
            list.sort_by_key(|r| r.game_no.unwrap_or(0));
        }
    }

    groups
}

/// Canonical decision key `"<game_no>:<decision_no>"` used by backend AI evidence refs.
pub fn review_decision_key(game_no: i32, decision_no: i32) -> String {
    format!("{game_no}:{decision_no}")
}

/// Parses an AI assessment evidence reference (`"2:14"` or `"2.14"`) into `(game_no, decision_no)`.
pub fn parse_evidence_ref(raw: &str) -> Option<(i32, i32)> {
    let trimmed = raw.trim();
    let (g, d) = trimmed
        .split_once(':')
        .or_else(|| trimmed.split_once('.'))?;
    let game_no: i32 = g.trim().parse().ok()?;
    let decision_no: i32 = d.trim().parse().ok()?;
    if game_no < 1 || decision_no < 1 {
        return None;
    }
    Some((game_no, decision_no))
}

/// Formats a backend evidence ref (`"2:14"`) as a compact clickable chip label (`"2.14"`).
pub fn format_evidence_ref_chip(raw: &str) -> String {
    match parse_evidence_ref(raw) {
        Some((g, d)) => format!("{g}.{d}"),
        None => raw.replace(':', "."),
    }
}

/// Single human decision entry inside a [`PlaySession`]'s learning review.
#[derive(Debug, Clone)]
pub struct ReviewDecisionEntry {
    pub key: String,
    pub game_no: i32,
    pub decision: Decision,
}

/// Resolved archived position + history index for a review decision.
#[derive(Debug, Clone)]
pub struct ReviewDecisionPosition {
    pub position: Position,
    pub history_index: usize,
}

/// Extracts all human decisions from `session.review` keyed by `"game_no:decision_no"`.
pub fn human_review_decisions(session: &PlaySession) -> Vec<ReviewDecisionEntry> {
    let Some(review) = &session.review else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for game in &review.games {
        for decision in &game.decisions {
            if decision.player == session.human_player {
                out.push(ReviewDecisionEntry {
                    key: review_decision_key(game.game_no, decision.decision_no),
                    game_no: game.game_no,
                    decision: decision.clone(),
                });
            }
        }
    }
    out
}

/// Resolves native decision ordinals against immutable archived source history.
pub fn build_learning_review_positions(
    review: &PlayReview,
    history: &PlayHistorySnapshots,
) -> BTreeMap<String, ReviewDecisionPosition> {
    let mut result = BTreeMap::new();
    for game in &review.games {
        let events: Vec<_> = history
            .items
            .iter()
            .filter(|item| item.game_no == game.game_no)
            .collect();
        let checkers: Vec<_> = events
            .iter()
            .copied()
            .filter(|item| item.kind == "checker")
            .collect();
        let mut cursor = 0usize;
        for decision in &game.decisions {
            let key = review_decision_key(game.game_no, decision.decision_no);
            let is_checker = decision.kind == "checker";
            let is_no_double =
                decision.kind == "cube" && decision.played.eq_ignore_ascii_case("no double");
            if is_checker || is_no_double {
                let Some(ordinal) = decision.checker_no.filter(|&o| o >= 1) else {
                    break;
                };
                let Some(&event) = checkers.get((ordinal - 1) as usize) else {
                    break;
                };
                if event.before.player != decision.player {
                    break;
                }
                let Some(at) = events.iter().position(|e| e.index == event.index) else {
                    break;
                };
                if at < cursor {
                    break;
                }
                if is_checker {
                    let Some([d0, d1]) = decision.dice else {
                        break;
                    };
                    let mut dec_dice = [d0, d1];
                    dec_dice.sort();
                    let mut ev_dice = event.before.dice.clone();
                    ev_dice.sort();
                    if ev_dice.len() != 2 || ev_dice != dec_dice {
                        break;
                    }
                    result.insert(
                        key,
                        ReviewDecisionPosition {
                            position: event.before.clone(),
                            history_index: event.index,
                        },
                    );
                    cursor = at + 1;
                } else {
                    let mut pos = event.before.clone();
                    pos.dice.clear();
                    result.insert(
                        key,
                        ReviewDecisionPosition {
                            position: pos,
                            history_index: event.index,
                        },
                    );
                    cursor = at;
                }
            } else if decision.kind == "cube" {
                let Some(&event) = events.get(cursor) else {
                    break;
                };
                if event.kind != "cube"
                    || event.before.player != decision.player
                    || !event.before.notation.eq_ignore_ascii_case(&decision.played)
                {
                    break;
                }
                result.insert(
                    key,
                    ReviewDecisionPosition {
                        position: event.before.clone(),
                        history_index: event.index,
                    },
                );
                cursor += 1;
            } else {
                break;
            }
        }
    }
    result
}

/// Active sub-tab inside an open point-match Study report.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ReportDetailTab {
    #[default]
    Assessment,
    Decisions,
}

impl ReportDetailTab {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Assessment => "assessment",
            Self::Decisions => "decisions",
        }
    }
}

/// Archive filter pill for Study → Reports.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ReportArchiveFilter {
    #[default]
    All,
    PointMatches,
    Money,
    Assessed,
}

impl ReportArchiveFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::PointMatches, Self::Money, Self::Assessed];

    pub fn matches(self, report: &StudyReportSummary) -> bool {
        match self {
            Self::All => true,
            Self::PointMatches => report.match_length > 0,
            Self::Money => report.match_length == 0,
            Self::Assessed => report.has_assessment,
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::All => "filterAll",
            Self::PointMatches => "filterPointMatches",
            Self::Money => "filterMoney",
            Self::Assessed => "filterAssessed",
        }
    }
}

/// Interactive state for Study → Reports & AI Assessment.
pub struct StudyReportsState {
    pub reports: Vec<StudyReportSummary>,
    pub archive_filter: ReportArchiveFilter,
    pub next_cursor: Option<String>,
    pub loading: bool,
    pub loading_more: bool,
    pub error: Option<String>,

    // Open report detail view
    pub open_report_id: Option<Uuid>,
    pub open_session: Option<PlaySession>,
    pub open_loading: bool,
    pub open_error: Option<String>,
    pub detail_tab: ReportDetailTab,

    // AI Assessment state (pushed via subscribe_assessment_updates)
    pub assessment: Option<AssessmentState>,
    pub assessment_loading: bool,
    pub assessment_error: Option<String>,
    pub selected_ref_key: Option<String>,

    // Archived positions for board preview (shared by Assessment ref chips & Decisions list)
    pub positions: BTreeMap<String, ReviewDecisionPosition>,
    pub positions_loading: bool,
    pub positions_error: Option<String>,
    pub preview_mode: BoardViewMode,
    pub selected_decision_index: Option<usize>,
    pub expanded_attempt_key: Option<String>,
    pub preview_board_view: Entity<BoardView>,

    // Pending match_id requested via `StudyWorkspace::open_report_for_match`
    pub pending_open_match_id: Option<Uuid>,
}

impl StudyReportsState {
    pub fn new(preview_board_view: Entity<BoardView>) -> Self {
        Self {
            reports: Vec::new(),
            archive_filter: ReportArchiveFilter::All,
            next_cursor: None,
            loading: false,
            loading_more: false,
            error: None,
            open_report_id: None,
            open_session: None,
            open_loading: false,
            open_error: None,
            detail_tab: ReportDetailTab::Assessment,
            assessment: None,
            assessment_loading: false,
            assessment_error: None,
            selected_ref_key: None,
            positions: BTreeMap::new(),
            positions_loading: false,
            positions_error: None,
            preview_mode: BoardViewMode::Arrows,
            selected_decision_index: None,
            expanded_attempt_key: None,
            preview_board_view,
            pending_open_match_id: None,
        }
    }

    pub fn close_open_report(&mut self) {
        self.open_report_id = None;
        self.open_session = None;
        self.open_loading = false;
        self.open_error = None;
        self.assessment = None;
        self.assessment_loading = false;
        self.assessment_error = None;
        self.selected_ref_key = None;
        self.positions.clear();
        self.positions_loading = false;
        self.positions_error = None;
        self.selected_decision_index = None;
        self.expanded_attempt_key = None;
    }

    /// Selects an evidence reference chip (`"game:decision"` or `"game.decision"`) and syncs board preview.
    pub fn select_evidence_ref(&mut self, reference: &str, cx: &mut App) -> bool {
        let canonical = match parse_evidence_ref(reference) {
            Some((g, d)) => review_decision_key(g, d),
            None => reference.to_string(),
        };
        let Some(session) = &self.open_session else {
            return false;
        };
        let entries = human_review_decisions(session);
        let Some(idx) = entries.iter().position(|e| e.key == canonical) else {
            return false;
        };
        self.selected_ref_key = Some(canonical);
        self.selected_decision_index = Some(idx);
        self.sync_preview_board(cx);
        true
    }

    /// Steps selected decision in `PlayLearningReview` via keyboard (`ArrowUp` / `ArrowDown`).
    pub fn step_decision(&mut self, delta: isize, cx: &mut App) -> bool {
        let Some(session) = &self.open_session else {
            return false;
        };
        let entries = human_review_decisions(session);
        if entries.is_empty() {
            return false;
        }
        let next_idx = match self.selected_decision_index {
            Some(cur) => (cur as isize + delta).clamp(0, (entries.len() - 1) as isize) as usize,
            None => 0,
        };
        self.selected_decision_index = Some(next_idx);
        self.selected_ref_key = Some(entries[next_idx].key.clone());
        self.sync_preview_board(cx);
        true
    }

    pub fn sync_preview_board(&self, cx: &mut App) {
        let Some(session) = &self.open_session else {
            return;
        };
        let Some(ref_key) = &self.selected_ref_key else {
            return;
        };
        let Some(resolved) = self.positions.get(ref_key) else {
            return;
        };
        let entry = human_review_decisions(session)
            .into_iter()
            .find(|e| &e.key == ref_key);

        let bot_name = engine_display_name(&session.engine.id);
        let (white, black) = if session.human_player == 0 {
            (session.human_name.clone(), bot_name.to_string())
        } else {
            (bot_name.to_string(), session.human_name.clone())
        };
        let bp = position_to_board_position(&resolved.position);
        let preview = entry
            .as_ref()
            .filter(|e| e.decision.kind == "checker")
            .and_then(|e| preview_for_notation(&resolved.position, &e.decision.best));
        let mode = if preview.is_some() {
            self.preview_mode
        } else {
            BoardViewMode::Before
        };

        self.preview_board_view.update(cx, |bv, cx| {
            bv.set_players(white, black, cx);
            bv.set_show_pip_counts(true, cx);
            bv.set_position(bp, cx);
            bv.set_interaction(None, cx);
            bv.set_preview(preview, mode, cx);
        });
    }
}

/// Callbacks wired from `StudyWorkspace` into the Reports renderer.
pub struct ReportsCallbacks {
    pub on_refresh: UiAction,
    pub on_load_more: UiAction,
    pub on_set_filter: UiCallback<ReportArchiveFilter>,
    pub on_open_report: UiCallback<Uuid>,
    pub on_close_report: UiAction,
    pub on_select_detail_tab: UiCallback<ReportDetailTab>,
    pub on_start_assessment: UiAction,
    pub on_retry_assessment: UiAction,
    pub on_select_ref: UiCallback<String>,
    pub on_clear_ref: UiAction,
    pub on_preview_mode: UiCallback<BoardViewMode>,
    pub on_toggle_attempts: UiCallback<String>,
    pub on_open_in_analysis: UiCallback3<Uuid, Option<i32>, Option<i32>>,
}

/// Collect matches from the text actually rendered on this tab, in reading order.
pub(super) struct ReportText<'a> {
    pub query: Option<&'a regex::Regex>,
    pub current: usize,
    pub count: usize,
    pub palette: NeonPalette,
}

struct PreparedReportTextRun {
    id: SharedString,
    value: SharedString,
    highlights: Vec<(std::ops::Range<usize>, gpui_kit::HighlightStyle)>,
    reveal: Option<std::ops::Range<usize>>,
}

impl PreparedReportTextRun {
    fn into_selectable(self) -> gpui_kit::base::SelectableText {
        let mut run = gpui_kit::base::SelectableText::new(self.id, self.value);
        if let Some(range) = self.reveal {
            run = run.reveal_range(range);
        }
        if !self.highlights.is_empty() {
            run = run.highlights(self.highlights);
        }
        run
    }
}

impl ReportText<'_> {
    fn prepare_run(
        &mut self,
        id: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> PreparedReportTextRun {
        let value = value.into();
        let mut highlights = Vec::new();
        let mut reveal = None;
        if let Some(query) = self.query {
            for found in query.find_iter(&value) {
                let active = self.count == self.current;
                self.count += 1;
                if active {
                    reveal = Some(found.range());
                }
                highlights.push((
                    found.range(),
                    gpui_kit::HighlightStyle {
                        background_color: Some(if active {
                            self.palette.accent
                        } else {
                            self.palette.warning_bg
                        }),
                        color: Some(if active {
                            self.palette.accent_text
                        } else {
                            self.palette.warning_text
                        }),
                        ..Default::default()
                    },
                ));
            }
        }
        PreparedReportTextRun {
            id: id.into(),
            value,
            highlights,
            reveal,
        }
    }

    fn run(
        &mut self,
        id: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> gpui_kit::base::SelectableText {
        self.prepare_run(id, value).into_selectable()
    }
}

// GPUI also emits a row click on mouse-up after a text selection drag.
fn activates_report_row(event: &ClickEvent) -> bool {
    !matches!(event, ClickEvent::Mouse(mouse) if (mouse.up.position - mouse.down.position).magnitude() > 2.)
}

/// Renders Study → Reports (archive list OR open 2-tab point-match report / learning review).
pub(super) fn render_study_reports(
    state: &StudyReportsState,
    palette: NeonPalette,
    cb: ReportsCallbacks,
    text: &mut ReportText,
    cx: &App,
) -> impl IntoElement {
    if state.open_report_id.is_some() {
        return render_open_report(state, palette, cb, text, cx).into_any_element();
    }
    render_reports_archive(state, palette, cb, text, cx).into_any_element()
}

fn render_reports_archive(
    state: &StudyReportsState,
    palette: NeonPalette,
    cb: ReportsCallbacks,
    text: &mut ReportText,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let on_ref = cb.on_refresh.clone();

    let mut root = div()
        .id("study-reports-archive")
        .test_support()
        .v_flex()
        .gap(px(12.0))
        .w_full()
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .v_flex()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_panel()
                                .text_color(palette.text)
                                .child(I18n::t(locale, "study", "archive")),
                        )
                        .child(div().text_meta().text_color(palette.muted).child(I18n::t(
                            locale,
                            "study",
                            "description",
                        ))),
                )
                .child(
                    ActionButton::new("study-reports-refresh")
                        .icon(ActionIconName::Refresh)
                        .label(I18n::t(locale, "study", "refresh"))
                        .disabled(state.loading)
                        .palette(palette)
                        .on_click(move |_, window, cx| on_ref(window, cx)),
                ),
        );

    if let Some(err) = &state.error {
        let on_retry = cb.on_refresh.clone();
        root = root.child(
            StatusBanner::new("study-reports-err", BannerKind::Error, err.clone())
                .palette(palette)
                .on_retry(I18n::t(locale, "study", "retry"), move |_, window, cx| {
                    on_retry(window, cx)
                }),
        );
    }

    if state.loading && state.reports.is_empty() {
        return root.child(
            div()
                .p(px(20.0))
                .text_body()
                .text_color(palette.muted)
                .child(I18n::t(locale, "study", "loading")),
        );
    }

    if state.reports.is_empty() {
        return root.child(
            EmptyState::new(
                "study-reports-empty",
                I18n::t(locale, "study", "empty"),
                I18n::t(locale, "study", "emptyHelp"),
            )
            .icon(ActionIconName::Analysis)
            .palette(palette),
        );
    }

    let mut filter_bar = div()
        .id("study-reports-filter-bar")
        .test_support()
        .h_flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.0));
    for filter in ReportArchiveFilter::ALL {
        let active = state.archive_filter == filter;
        let on_filter = cb.on_set_filter.clone();
        filter_bar = filter_bar.child(
            gpui_kit::base::Button::new(SharedString::from(format!(
                "study-reports-filter-{}",
                filter.key()
            )))
            .px(px(10.0))
            .py(px(4.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(if active {
                palette.accent
            } else {
                palette.border
            })
            .bg(if active {
                palette.selected
            } else {
                palette.surface
            })
            .text_meta()
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .text_color(if active { palette.accent } else { palette.text })
            .cursor_pointer()
            .on_click(move |_, window, cx| on_filter(filter, window, cx))
            .child(I18n::t(locale, "study", filter.key())),
        );
    }
    root = root.child(filter_bar);

    let filtered_reports: Vec<&StudyReportSummary> = state
        .reports
        .iter()
        .filter(|r| state.archive_filter.matches(r))
        .collect();
    if filtered_reports.is_empty() {
        return root.child(
            EmptyState::new(
                "study-reports-filtered-empty",
                I18n::t(locale, "study", "archive"),
                I18n::t(locale, "study", "noMatchingReports"),
            )
            .icon(ActionIconName::Filter)
            .palette(palette),
        );
    }

    let filtered_owned: Vec<StudyReportSummary> = Vec::new();
    let _ = filtered_owned;
    for group in group_study_report_refs(&filtered_reports) {
        match group {
            StudyReportGroup::MoneySession {
                session_id,
                reports,
            } => {
                let first = reports[0];
                let score_txt = format!(
                    "{}–{}",
                    first.session_scores.first().copied().unwrap_or(0),
                    first.session_scores.get(1).copied().unwrap_or(0)
                );
                let card = div()
                    .id(SharedString::from(format!("money-session-{session_id}")))
                    .test_support()
                    .v_flex()
                    .gap(px(8.0))
                    .p(px(12.0))
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(div().text_panel().text_color(palette.text).child(
                                        format!(
                                            "{} · {}",
                                            I18n::t(locale, "study", "moneySession"),
                                            first.name
                                        ),
                                    ))
                                    .child(
                                        div()
                                            .text_meta()
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(palette.surface_alt)
                                            .text_color(palette.muted)
                                            .child(I18n::t(
                                                locale,
                                                "study",
                                                if first.money_session_ended {
                                                    "ended"
                                                } else {
                                                    "ongoing"
                                                },
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_meta()
                                    .tabular_nums()
                                    .text_color(palette.muted)
                                    .child(format!(
                                        "{}: {score_txt} · {} {}",
                                        I18n::t(locale, "study", "totalScore"),
                                        reports.len(),
                                        I18n::t(locale, "study", "gameReports")
                                    )),
                            ),
                    );

                root = root.child(card.child(report_table(
                    SharedString::from(format!("money-reports-{session_id}")),
                    "money-reports",
                    reports,
                    palette,
                    cb.on_open_report.clone(),
                    text,
                    cx,
                )));
            }
            StudyReportGroup::PointMatches { id, reports } => {
                root = root.child(report_table(
                    SharedString::from(format!("point-reports-{id}")),
                    "point-reports",
                    reports,
                    palette,
                    cb.on_open_report.clone(),
                    text,
                    cx,
                ));
            }
        }
    }

    if state.next_cursor.is_some() {
        let on_more = cb.on_load_more.clone();
        root = root.child(
            div().h_flex().justify_center().child(
                ActionButton::new("study-reports-load-more")
                    .label(I18n::t(locale, "study", "more"))
                    .disabled(state.loading_more)
                    .palette(palette)
                    .on_click(move |_, window, cx| on_more(window, cx)),
            ),
        );
    }

    root
}

fn report_table(
    id: SharedString,
    table_id: &'static str,
    reports: Vec<&StudyReportSummary>,
    palette: NeonPalette,
    on_open: UiCallback<Uuid>,
    text: &mut ReportText,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let layout = table::Layout::new(table_id, cx);
    let columns = layout.columns([
        (Fill(0.), I18n::t(locale, "study", "match")),
        (Fixed(100.), I18n::t(locale, "study", "pr")),
        (Fixed(110.), I18n::t(locale, "library", "actions")),
    ]);
    struct PreparedReportRow {
        id: Uuid,
        title: PreparedReportTextRun,
        meta: PreparedReportTextRun,
        pr: PreparedReportTextRun,
        pr_missing: bool,
        has_assessment: bool,
    }
    let prepared: Vec<PreparedReportRow> = layout
        .sorted(reports, |report, col| match col {
            0 => table::SortKey::text(&report.name),
            1 => table::SortKey::optional(report.first_attempt_rating),
            _ => table::SortKey::Missing,
        })
        .into_iter()
        .map(|rep| {
            let rid = rep.id;
            let score = format!(
                "{}–{}",
                rep.scores.first().copied().unwrap_or(0),
                rep.scores.get(1).copied().unwrap_or(0)
            );
            let pr_missing = rep.first_attempt_rating.is_none();
            let pr = rep
                .first_attempt_rating
                .map(|v| format_pr(locale, v))
                .unwrap_or_else(|| "—".into());
            let title = if let Some(g) = rep.game_no {
                format!("{} · #{}", rep.name, g)
            } else {
                format!(
                    "{} ({})",
                    rep.name,
                    I18n::match_length(locale, rep.match_length)
                )
            };
            let meta = format!(
                "{} · {} · {} · {} · {}",
                format_datetime_short_local(locale, rep.updated_at),
                score,
                play_mode_str_label(locale, &rep.play_mode),
                I18n::t(
                    locale,
                    "play-mode",
                    if rep.assisted {
                        "assisted"
                    } else {
                        "independent"
                    }
                ),
                format_ply(locale, u32::try_from(rep.analysis_plies).unwrap_or(0)),
            );
            PreparedReportRow {
                id: rid,
                title: text.prepare_run(format!("report-title-{rid}"), title),
                meta: text.prepare_run(format!("report-meta-{rid}"), meta),
                pr: text.prepare_run(format!("report-pr-{rid}"), pr),
                pr_missing,
                has_assessment: rep.has_assessment,
            }
        })
        .collect();
    let row_count = prepared.len();
    let prepared = std::sync::Arc::new(prepared);
    let list_height = px((row_count as f32 * 52.0).clamp(52.0, 520.0));
    let list_id = SharedString::from(format!("{id}-list"));
    let rows_list = uniform_list(list_id, row_count, move |range, _window, _cx| {
        let cell = table::cells(&columns);
        let mut out = Vec::with_capacity(range.len());
        for idx in range {
            let Some(row) = prepared.get(idx) else {
                continue;
            };
            let on_open = on_open.clone();
            let rid = row.id;
            let hover_bg = palette.surface_alt;
            let title_run = PreparedReportTextRun {
                id: row.title.id.clone(),
                value: row.title.value.clone(),
                highlights: row.title.highlights.clone(),
                reveal: row.title.reveal.clone(),
            }
            .into_selectable();
            let meta_run = PreparedReportTextRun {
                id: row.meta.id.clone(),
                value: row.meta.value.clone(),
                highlights: row.meta.highlights.clone(),
                reveal: row.meta.reveal.clone(),
            }
            .into_selectable();
            let pr_run = PreparedReportTextRun {
                id: row.pr.id.clone(),
                value: row.pr.value.clone(),
                highlights: row.pr.highlights.clone(),
                reveal: row.pr.reveal.clone(),
            }
            .into_selectable();

            out.push(
                table::activatable(
                    table::row(
                        SharedString::from(format!("study-report-row-{rid}")),
                        idx + 2,
                        palette,
                    ),
                    palette,
                )
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(move |event, window, cx| {
                    if activates_report_row(event) {
                        on_open(rid, window, cx);
                    }
                })
                .child(
                    cell(1)
                        .v_flex()
                        .gap(px(2.0))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_body()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text)
                                        .truncate()
                                        .child(title_run),
                                )
                                .when(row.has_assessment, |this| {
                                    this.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(palette.selected)
                                            .border_1()
                                            .border_color(palette.accent)
                                            .text_micro()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(palette.accent)
                                            .child(I18n::t(locale, "study", "assessedBadge")),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_meta()
                                .tabular_nums()
                                .text_color(palette.muted)
                                .child(meta_run),
                        ),
                )
                .child(
                    cell(2).tabular_nums().text_color(palette.text).child(
                        div()
                            .id(SharedString::from(format!("study-report-pr-{rid}")))
                            .when(row.pr_missing, |this| {
                                let tip = I18n::t(locale, "study", "prUnavailableHint").to_string();
                                this.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                            })
                            .child(pr_run),
                    ),
                )
                .child(
                    cell(3)
                        .text_label()
                        .text_color(palette.accent)
                        .child(I18n::t(locale, "study", "open")),
                ),
            );
        }
        out
    })
    .w_full()
    .h(list_height);

    let grid = table::sized(id, palette, columns.map(|(width, _)| width), 6.)
        .accessibility_label(I18n::t(locale, "study", "archive"))
        .row_count(row_count + 1)
        .column_count(columns.len())
        .child(
            table::header("heading", palette).children(columns.iter().enumerate().map(
                |(index, (width, label))| {
                    width.apply(if index < 2 {
                        layout.heading(index, label, palette)
                    } else {
                        layout.head(index, palette).child(*label)
                    })
                },
            )),
        )
        .child(rows_list);
    table::scroll("reports-scroll", grid)
}

fn render_open_report(
    state: &StudyReportsState,
    palette: NeonPalette,
    cb: ReportsCallbacks,
    text: &mut ReportText,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let on_close = cb.on_close_report.clone();

    let mut header = div()
        .h_flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .pb(px(10.0))
        .border_b_1()
        .border_color(palette.border)
        .child(
            ActionButton::new("study-report-back")
                .icon(ActionIconName::Back)
                .label(I18n::t(locale, "match-assessment", "back"))
                .shortcut("Escape")
                .palette(palette)
                .on_click(move |_, window, cx| on_close(window, cx)),
        );

    if let Some(session) = &state.open_session
        && let Some(match_id) = session.library_match_id
    {
        let on_open_analysis = cb.on_open_in_analysis.clone();
        header = header.child(
            ActionButton::new("study-report-open-analysis")
                .icon(ActionIconName::Analysis)
                .label(I18n::t(locale, "workspace", "analysis"))
                .palette(palette)
                .on_click(move |_, window, cx| on_open_analysis(match_id, None, None, window, cx)),
        );
    }

    let mut root = div()
        .id("study-report-detail")
        .test_support()
        .v_flex()
        .gap(px(12.0))
        .w_full()
        .child(header);

    if state.open_loading {
        return root.child(
            div()
                .p(px(20.0))
                .text_body()
                .text_color(palette.muted)
                .child(I18n::t(locale, "study", "loadingReport")),
        );
    }
    if let (Some(err), Some(report_id)) = (&state.open_error, state.open_report_id) {
        let open_report = cb.on_open_report.clone();
        return root.child(
            StatusBanner::new("study-report-open-err", BannerKind::Error, err.clone())
                .palette(palette)
                .on_retry(I18n::t(locale, "study", "retry"), move |_, window, cx| {
                    open_report(report_id, window, cx);
                }),
        );
    }

    let Some(session) = &state.open_session else {
        return root;
    };

    let is_point_match = session.match_length > 0;
    if is_point_match {
        let on_tab = cb.on_select_detail_tab.clone();
        let tab_items = vec![
            TextNavItem::new(
                ReportDetailTab::Assessment.id(),
                I18n::t(locale, "match-assessment", "tab"),
            )
            .element_id("report-tab-assessment"),
            TextNavItem::new(
                ReportDetailTab::Decisions.id(),
                I18n::t(locale, "study", "decisions"),
            )
            .element_id("report-tab-decisions"),
        ];
        root = root.child(
            TextNavBar::new("study-report-detail-tabs", tab_items)
                .active(Some(state.detail_tab.id()))
                .density(TextNavDensity::Inline)
                .palette(palette)
                .on_select(move |id, window, cx| {
                    let tab = if id == ReportDetailTab::Decisions.id() {
                        ReportDetailTab::Decisions
                    } else {
                        ReportDetailTab::Assessment
                    };
                    on_tab(tab, window, cx);
                }),
        );
    }

    if is_point_match && state.detail_tab == ReportDetailTab::Assessment {
        root.child(render_match_assessment_panel(
            state, session, palette, cb, text, cx,
        ))
    } else {
        root.child(render_play_learning_review(
            state, session, palette, cb, text, cx,
        ))
    }
}

/// Renders structured JSON AI Match Assessment (`MatchAssessmentPanel`) — NEVER Markdown!
fn render_match_assessment_panel(
    state: &StudyReportsState,
    session: &PlaySession,
    palette: NeonPalette,
    cb: ReportsCallbacks,
    text: &mut ReportText,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let entries: HashMap<String, ReviewDecisionEntry> = human_review_decisions(session)
        .into_iter()
        .map(|e| (e.key.clone(), e))
        .collect();

    let mut left = div()
        .id("study-match-assessment-panel")
        .test_support()
        .v_flex()
        .gap(px(14.0))
        .flex_1()
        .min_w(px(360.0));

    if session.match_forfeited {
        left = left.child(
            div()
                .text_meta()
                .text_color(palette.warning_text)
                .child(I18n::t(locale, "match-assessment", "forfeit")),
        );
    }

    if let Some(err) = &state.assessment_error {
        let on_retry = cb.on_retry_assessment.clone();
        left = left.child(
            StatusBanner::new("assessment-err", BannerKind::Error, err.clone())
                .palette(palette)
                .on_retry(I18n::t(locale, "study", "retry"), move |_, window, cx| {
                    on_retry(window, cx)
                }),
        );
    } else if state.assessment_loading && state.assessment.is_none() {
        left = left.child(div().text_body().text_color(palette.muted).child(I18n::t(
            locale,
            "match-assessment",
            "loading",
        )));
    } else if let Some(asmt_state) = &state.assessment {
        let active_job = asmt_state.job.as_ref().is_some_and(|j| {
            matches!(
                j.status,
                AssessmentStatus::Queued | AssessmentStatus::Running
            )
        });
        if active_job {
            let status_key = match asmt_state.job.as_ref().map(|j| &j.status) {
                Some(AssessmentStatus::Queued) => "queued",
                _ => "running",
            };
            left = left.child(
                StatusBanner::new(
                    "assessment-active-status",
                    BannerKind::Info,
                    I18n::t(locale, "match-assessment", status_key),
                )
                .palette(palette),
            );
        } else if let Some(output) = asmt_state.job.as_ref().and_then(|j| j.result.as_ref()) {
            // ── Structured JSON Sections (NOT Markdown) ─────────────────────
            let job = asmt_state.job.as_ref();
            let basis = assessment_basis_line(
                locale,
                job.map(|j| j.model.as_str()).unwrap_or(""),
                job.and_then(|j| j.reasoning_effort),
                session
                    .review
                    .as_ref()
                    .map(|r| u32::try_from(r.analysis_plies).unwrap_or(0)),
            );
            left = left
                .child(
                    div()
                        .text_meta()
                        .text_color(palette.muted)
                        .child(text.run("assessment-basis", basis)),
                )
                .child(
                    div()
                        .id("assessment-summary")
                        .test_support()
                        .p(px(14.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface)
                        .text_body()
                        .text_color(palette.text)
                        .child(text.run("summary", output.summary.clone())),
                )
                .child(
                    div()
                        .id("assessment-next-focus")
                        .test_support()
                        .v_flex()
                        .gap(px(4.0))
                        .p(px(14.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface)
                        .child(div().text_panel().text_color(palette.text).child(text.run(
                            "heading-focus",
                            I18n::t(locale, "match-assessment", "focus"),
                        )))
                        .child(
                            div()
                                .text_body()
                                .text_color(palette.text)
                                .child(text.run("focus", output.next_match_focus.clone())),
                        ),
                );

            // Topics section with clickable `game.decision` ref chips
            if !output.topics.is_empty() {
                let mut topics_box = div()
                    .id("assessment-topics")
                    .test_support()
                    .v_flex()
                    .gap(px(8.0))
                    .p(px(14.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .child(div().text_panel().text_color(palette.text).child(text.run(
                        "heading-themes",
                        I18n::t(locale, "match-assessment", "themes"),
                    )));
                for (t_idx, topic) in output.topics.iter().enumerate() {
                    let mut chips = div().h_flex().flex_wrap().gap(px(6.0));
                    for (r_idx, ref_str) in topic.evidence_refs.iter().enumerate() {
                        if entries.contains_key(ref_str) {
                            let rk = ref_str.clone();
                            let on_ref = cb.on_select_ref.clone();
                            let active =
                                state.selected_ref_key.as_deref() == Some(ref_str.as_str());
                            chips = chips.child(
                                ActionButton::new(SharedString::from(format!(
                                    "assessment-topic-ref-{t_idx}-{r_idx}"
                                )))
                                .label(format_evidence_ref_chip(ref_str))
                                .active(active)
                                .palette(palette)
                                .on_click(move |_, window, cx| on_ref(rk.clone(), window, cx)),
                            );
                        }
                    }
                    topics_box = topics_box.child(
                        div()
                            .v_flex()
                            .gap(px(4.0))
                            .p(px(8.0))
                            .rounded(px(6.0))
                            .bg(palette.surface_alt)
                            .child(
                                div()
                                    .text_label()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(palette.text)
                                    .child(text.run(
                                        format!("topic-{t_idx}"),
                                        topic_name_label(locale, topic.topic),
                                    )),
                            )
                            .child(div().text_body().text_color(palette.text).child(
                                text.run(format!("observation-{t_idx}"), topic.observation.clone()),
                            ))
                            .child(chips),
                    );
                }
                left = left.child(topics_box);
            }

            // Key Decisions section
            if !output.key_decisions.is_empty() {
                let mut kd_box = div()
                    .id("assessment-key-decisions")
                    .test_support()
                    .v_flex()
                    .gap(px(8.0))
                    .p(px(14.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .child(div().text_panel().text_color(palette.text).child(text.run(
                        "heading-examples",
                        I18n::t(locale, "match-assessment", "examples"),
                    )));
                for (idx, item) in output.key_decisions.iter().enumerate() {
                    let Some(details) = entries.get(&item.evidence_ref) else {
                        continue;
                    };
                    let d = &details.decision;
                    let rk = item.evidence_ref.clone();
                    let on_ref = cb.on_select_ref.clone();
                    kd_box = kd_box.child(
                        div()
                            .v_flex()
                            .gap(px(4.0))
                            .p(px(10.0))
                            .rounded(px(6.0))
                            .bg(palette.surface_alt)
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_label()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(palette.text)
                                            .child(text.run(
                                                format!("key-ref-{idx}"),
                                                format!(
                                                    "{}.{} · {}",
                                                    details.game_no,
                                                    d.decision_no,
                                                    I18n::t(
                                                        locale,
                                                        "match-assessment",
                                                        if d.kind == "cube" {
                                                            "cube"
                                                        } else {
                                                            "checker"
                                                        }
                                                    )
                                                ),
                                            )),
                                    )
                                    .child(
                                        ActionButton::new(SharedString::from(format!(
                                            "assessment-kd-preview-{idx}"
                                        )))
                                        .icon(ActionIconName::View)
                                        .label(I18n::t(locale, "match-assessment", "preview"))
                                        .palette(palette)
                                        .on_click(
                                            move |_, window, cx| on_ref(rk.clone(), window, cx),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_meta()
                                    .tabular_nums()
                                    .text_color(palette.muted)
                                    .child(text.run(
                                        format!("comparison-{idx}"),
                                        format!(
                                            "{} → {} · Δ {} EMG",
                                            localize_decision(locale, &d.played),
                                            localize_decision(locale, &d.best),
                                            format_decimal(locale, d.equity_loss, 3, 3)
                                        ),
                                    )),
                            )
                            .child(div().text_body().text_color(palette.text).child(
                                text.run(format!("explanation-{idx}"), item.explanation.clone()),
                            ))
                            .child(div().text_meta().text_color(palette.muted).child(
                                text.run(format!("question-{idx}"), item.next_question.clone()),
                            )),
                    );
                }
                left = left.child(kd_box);
            }

            // Training Exercises section
            if !output.training.is_empty() {
                let mut tr_box = div()
                    .id("assessment-training")
                    .test_support()
                    .v_flex()
                    .gap(px(8.0))
                    .p(px(14.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .child(div().text_panel().text_color(palette.text).child(text.run(
                        "heading-training",
                        I18n::t(locale, "match-assessment", "training"),
                    )));
                for (t_idx, tr) in output.training.iter().enumerate() {
                    let mut chips = div().h_flex().flex_wrap().gap(px(6.0));
                    for (r_idx, ref_str) in tr.evidence_refs.iter().enumerate() {
                        if entries.contains_key(ref_str) {
                            let rk = ref_str.clone();
                            let on_ref = cb.on_select_ref.clone();
                            chips = chips.child(
                                ActionButton::new(SharedString::from(format!(
                                    "assessment-training-ref-{t_idx}-{r_idx}"
                                )))
                                .label(format_evidence_ref_chip(ref_str))
                                .palette(palette)
                                .on_click(move |_, window, cx| on_ref(rk.clone(), window, cx)),
                            );
                        }
                    }
                    tr_box =
                        tr_box.child(
                            div()
                                .v_flex()
                                .gap(px(4.0))
                                .p(px(8.0))
                                .rounded(px(6.0))
                                .bg(palette.surface_alt)
                                .child(
                                    div()
                                        .text_label()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(palette.text)
                                        .child(text.run(
                                            format!("training-focus-{t_idx}"),
                                            tr.focus.clone(),
                                        )),
                                )
                                .child(div().text_body().text_color(palette.text).child(
                                    text.run(format!("exercise-{t_idx}"), tr.exercise.clone()),
                                ))
                                .child(div().text_meta().text_color(palette.muted).child(text.run(
                                    format!("criterion-{t_idx}"),
                                    tr.success_criterion.clone(),
                                )))
                                .child(chips),
                        );
                }
                left = left.child(tr_box);
            }

            // Limitations section
            if !output.limitations.is_empty() {
                let mut lim_box = div()
                    .id("assessment-limitations")
                    .test_support()
                    .v_flex()
                    .gap(px(4.0))
                    .p(px(14.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .child(div().text_panel().text_color(palette.text).child(text.run(
                        "heading-limitations",
                        I18n::t(locale, "match-assessment", "limitations"),
                    )));
                for (idx, item) in output.limitations.iter().enumerate() {
                    lim_box = lim_box.child(
                        div()
                            .text_meta()
                            .text_color(palette.muted)
                            .child(text.run(format!("limitation-{idx}"), format!("• {item}"))),
                    );
                }
                left = left.child(lim_box);
            }
        } else {
            // Idle / failed / unavailable state
            if let Some(fail) = asmt_state
                .job
                .as_ref()
                .filter(|j| matches!(j.status, AssessmentStatus::Failed))
                .and_then(|j| j.error.as_ref())
            {
                let key = match fail {
                    Failure::InvalidReport => "invalid",
                    Failure::Interrupted => "interrupted",
                    Failure::SourceUnavailable => "source",
                    Failure::NotConfigured => "configuration",
                    Failure::Provider => "failed",
                };
                left = left.child(
                    StatusBanner::new(
                        "assessment-failed-banner",
                        BannerKind::Error,
                        I18n::t(locale, "match-assessment", key),
                    )
                    .palette(palette),
                );
            }
            match asmt_state.availability {
                Availability::Ready => {
                    let on_start = cb.on_start_assessment.clone();
                    left = left.child(
                        ActionButton::new("assessment-create-btn")
                            .icon(ActionIconName::Analysis)
                            .label(I18n::t(locale, "match-assessment", "create"))
                            .primary()
                            .palette(palette)
                            .on_click(move |_, window, cx| on_start(window, cx)),
                    );
                }
                Availability::MissingAnalysis => {
                    left = left.child(div().text_body().text_color(palette.muted).child(I18n::t(
                        locale,
                        "match-assessment",
                        "missing",
                    )));
                }
                Availability::Unsupported => {
                    left = left.child(div().text_body().text_color(palette.muted).child(I18n::t(
                        locale,
                        "match-assessment",
                        "unsupported",
                    )));
                }
                Availability::NotConfigured => {
                    left = left.child(div().text_body().text_color(palette.muted).child(I18n::t(
                        locale,
                        "match-assessment",
                        "configuration",
                    )));
                }
            }
        }
    }

    let preview_panel = state.selected_ref_key.as_ref().and_then(|key| {
        entries
            .get(key)
            .map(|entry| render_archived_decision_preview(state, session, entry, palette, &cb, cx))
    });

    div()
        .h_flex()
        .items_start()
        .gap(px(16.0))
        .w_full()
        .child(left)
        .when_some(preview_panel, |this, panel| this.child(panel))
}

/// Renders Tab 2: `PlayLearningReview` (first-attempt PR, keyboard-navigable decisions, attempt history).
fn render_play_learning_review(
    state: &StudyReportsState,
    session: &PlaySession,
    palette: NeonPalette,
    cb: ReportsCallbacks,
    text: &mut ReportText,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let entries = human_review_decisions(session);
    let review = session.review.as_ref();

    let mut summary_strip = div()
        .id("play-learning-review-summary")
        .test_support()
        .h_flex()
        .flex_wrap()
        .gap(px(12.0))
        .p(px(12.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface);

    if let Some(rev) = review {
        let pr_str = rev
            .first_attempt_rating
            .map(|v| format_pr(locale, v))
            .unwrap_or_else(|| "—".into());
        summary_strip = summary_strip
            .child(metric_pill(
                I18n::t(locale, "play-mode", "firstPr"),
                pr_str,
                palette,
                text,
            ))
            .child(metric_pill(
                I18n::t(locale, "play-mode", "totalLoss"),
                format_decimal(locale, rev.first_attempt_loss, 3, 3),
                palette,
                text,
            ))
            .child(metric_pill(
                I18n::t(locale, "play-mode", "attempts"),
                format!("{} (↻ {})", rev.first_attempt_count, rev.retry_count),
                palette,
                text,
            ))
            .child(metric_pill(
                I18n::t(locale, "play-mode", "analysisDepth"),
                format_ply(locale, u32::try_from(rev.analysis_plies).unwrap_or(0)),
                palette,
                text,
            ));
    }

    let layout = table::Layout::new("play-learning-review-decisions", cx);
    let columns = layout.columns([
        (
            Fixed(46.),
            I18n::t(locale, "position-browser", "moveNumber"),
        ),
        (Fill(0.), I18n::t(locale, "play-mode", "selected")),
        (Fixed(96.), I18n::t(locale, "play-mode", "loss")),
        (Fixed(94.), I18n::t(locale, "play-mode", "attempts")),
    ]);
    let cell = table::cells(&columns);
    let mut decision_list = table::sized(
        "play-learning-review-decisions",
        palette,
        columns.map(|(width, _)| width),
        6.,
    )
    .accessibility_label(I18n::t(locale, "study", "decisions"))
    .row_count(entries.len() + 1)
    .column_count(columns.len())
    .child(layout.text_header("heading", palette, &columns));
    // Match session.decisions accurately by `(game_no, history_index)` when archived positions
    // are resolved, falling back to per-game `(kind, notation)` occurrence ordinal so repeated
    // notations in one game never collide onto the first match.
    let mut attempts_by_key: HashMap<String, &neondojo::play::PlayDecision> = HashMap::new();
    let mut used_decision_ids: std::collections::HashSet<Uuid> = std::collections::HashSet::new();
    for entry in &entries {
        let is_cube = entry.decision.kind == "cube";
        let resolved_idx = state.positions.get(&entry.key).map(|p| p.history_index);
        let matched = if let Some(h_idx) = resolved_idx {
            session.decisions.iter().find(|d| {
                !d.attempts.is_empty()
                    && !used_decision_ids.contains(&d.id)
                    && d.game_no == entry.game_no
                    && d.history_index == h_idx
                    && (d.action.is_some() == is_cube)
            })
        } else {
            None
        }
        .or_else(|| {
            session.decisions.iter().find(|d| {
                !d.attempts.is_empty()
                    && !used_decision_ids.contains(&d.id)
                    && d.game_no == entry.game_no
                    && (d.action.is_some() == is_cube)
                    && d.notation
                        .as_deref()
                        .is_some_and(|n| n.eq_ignore_ascii_case(&entry.decision.played))
            })
        });
        if let Some(found) = matched {
            used_decision_ids.insert(found.id);
            attempts_by_key.insert(entry.key.clone(), found);
        }
    }
    let matching_attempts = |entry: &ReviewDecisionEntry| attempts_by_key.get(&entry.key).copied();
    let ordered = layout.sorted(entries.iter().enumerate(), |(_, entry), col| match col {
        0 => table::SortKey::Pair(entry.game_no, entry.decision.decision_no),
        1 => table::SortKey::text(&entry.decision.played),
        2 => table::SortKey::number(entry.decision.equity_loss),
        3 => table::SortKey::optional(
            matching_attempts(entry).map(|decision| decision.attempts.len() as f64),
        ),
        _ => table::SortKey::Missing,
    });
    for (row_index, (idx, entry)) in ordered.into_iter().enumerate() {
        let d = &entry.decision;
        let is_selected = state.selected_ref_key.as_deref() == Some(entry.key.as_str());
        let sev = session.error_thresholds.classify(d.equity_loss);
        let sev_style = SeverityStyle::resolve(sev, &palette);
        let rk = entry.key.clone();
        let on_sel = cb.on_select_ref.clone();
        let hover_bg = palette.surface_alt;

        let matching_attempts = matching_attempts(entry);
        let expanded = state.expanded_attempt_key.as_deref() == Some(entry.key.as_str());
        let rk_att = entry.key.clone();
        let on_toggle_att = cb.on_toggle_attempts.clone();

        let mut decision = cell(2).v_flex().text_color(palette.text).child(text.run(
            format!("decision-{idx}"),
            format!(
                "{} → {}",
                localize_decision(locale, &d.played),
                localize_decision(locale, &d.best)
            ),
        ));
        if expanded && let Some(pd) = matching_attempts {
            let mut att_list = div().v_flex().gap(px(3.0)).pl(px(18.0)).pt(px(4.0));
            for (a_idx, att) in pd.attempts.iter().enumerate() {
                att_list = att_list.child(
                    div()
                        .text_meta()
                        .tabular_nums()
                        .text_color(palette.muted)
                        .child(text.run(
                            format!("attempt-{idx}-{a_idx}"),
                            format!(
                            "#{}: {} ({})",
                            a_idx + 1,
                            localize_decision(locale, &att.notation),
                            att.loss
                                .map(|l| format!("−{}", format_decimal(locale, l, 3, 3)))
                                .unwrap_or_else(|| "—".into())
                        ),
                        )),
                );
            }
            decision = decision.child(att_list);
        }
        let row = table::activatable(
            table::row(
                SharedString::from(format!("learning-review-row-{idx}")),
                row_index + 2,
                palette,
            ),
            palette,
        )
        .aria_selected(is_selected)
        .bg(if is_selected {
            palette.selected
        } else {
            palette.surface
        })
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |event, window, cx| {
            if activates_report_row(event) {
                on_sel(rk.clone(), window, cx);
            }
        })
        .child(
            cell(1)
                .text_meta()
                .tabular_nums()
                .text_color(palette.muted)
                .child(text.run(
                    format!("decision-ref-{idx}"),
                    format!("{}.{}", entry.game_no, d.decision_no),
                )),
        )
        .child(decision)
        .child(
            cell(3)
                .v_flex()
                .items_start()
                .gap(px(2.))
                .text_color(palette.muted)
                .tabular_nums()
                .when(sev_style.is_error(), |this| {
                    this.child(
                        div()
                            .text_micro()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(4.))
                            .bg(sev_style.bg)
                            .text_color(sev_style.fg)
                            .child(sev_style.label(locale)),
                    )
                })
                .child(text.run(
                    format!("loss-{idx}"),
                    format!("−{}", format_decimal(locale, d.equity_loss, 3, 3)),
                )),
        )
        .child(cell(4).when_some(matching_attempts, |this, pd| {
            this.child(
                crate::ui::panel_toggle(
                    SharedString::from(format!("review-attempts-toggle-{idx}")),
                    format!(
                        "{} ({})",
                        I18n::t(locale, "play-mode", "attempts"),
                        pd.attempts.len()
                    ),
                    None,
                    expanded,
                )
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_toggle_att(rk_att.clone(), window, cx);
                }),
            )
        }));
        decision_list = decision_list.child(row);
    }

    let selected_entry = state
        .selected_ref_key
        .as_ref()
        .and_then(|key| entries.iter().find(|e| &e.key == key));

    div()
        .id("study-play-learning-review")
        .test_support()
        .v_flex()
        .gap(px(12.0))
        .w_full()
        .child(summary_strip)
        .child(
            div()
                .h_flex()
                .items_start()
                .gap(px(16.0))
                .w_full()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(360.))
                        .child(table::scroll("learning-review-scroll", decision_list)),
                )
                .when_some(selected_entry, |this, entry| {
                    this.child(render_archived_decision_preview(
                        state, session, entry, palette, &cb, cx,
                    ))
                }),
        )
}

fn render_archived_decision_preview(
    state: &StudyReportsState,
    session: &PlaySession,
    entry: &ReviewDecisionEntry,
    palette: NeonPalette,
    cb: &ReportsCallbacks,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let d = &entry.decision;
    let on_clear = cb.on_clear_ref.clone();
    let on_mode = cb.on_preview_mode.clone();

    let mut panel = div()
        .id("study-report-decision-preview")
        .test_support()
        .v_flex()
        .gap(px(10.0))
        .w(px(440.0))
        .flex_shrink_0()
        .p(px(12.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .child(div().text_panel().text_color(palette.text).child(format!(
                    "{} · {}.{}",
                    I18n::t(locale, "study", "decisionPreview"),
                    entry.game_no,
                    d.decision_no
                )))
                .child(
                    div()
                        .h_flex()
                        .gap(px(6.0))
                        .when_some(session.library_match_id, |this, match_id| {
                            let on_analysis = cb.on_open_in_analysis.clone();
                            let gno = entry.game_no;
                            let dno = d.decision_no;
                            this.child(
                                ActionButton::new("preview-open-in-analysis")
                                    .icon(ActionIconName::Analysis)
                                    .label(I18n::t(locale, "workspace", "analysis"))
                                    .palette(palette)
                                    .on_click(move |_, window, cx| {
                                        on_analysis(match_id, Some(gno), Some(dno), window, cx)
                                    }),
                            )
                        })
                        .child(
                            ActionButton::new("preview-close")
                                .icon(ActionIconName::Close)
                                .variant(ActionButtonVariant::Ghost)
                                .dense_nav()
                                .palette(palette)
                                .on_click(move |_, window, cx| on_clear(window, cx)),
                        ),
                ),
        );

    if state.positions_loading {
        panel = panel.child(div().text_meta().text_color(palette.muted).child(I18n::t(
            locale,
            "study",
            "loadingPosition",
        )));
    } else if let Some(resolved) = state.positions.get(&entry.key) {
        panel = panel
            .child(
                div()
                    .h(px(300.0))
                    .w_full()
                    .child(state.preview_board_view.clone()),
            )
            .when(d.kind == "checker", |this| {
                this.child(
                    PreviewBoardControls::new("report-preview-controls", state.preview_mode)
                        .palette(palette)
                        .on_mode(move |mode, window, cx| on_mode(mode, window, cx)),
                )
            });

        if d.kind == "checker"
            && resolved.position.board.len() == 26
            && resolved.position.dice.len() == 2
            && d.best != d.played
        {
            let mut board = [0i32; 26];
            board.copy_from_slice(&resolved.position.board);
            if let Ok(expl) = explain_checker_plays(
                board,
                resolved.position.player,
                [resolved.position.dice[0], resolved.position.dice[1]],
                &d.best,
                &d.played,
            ) {
                panel = panel.child(
                    MoveExplanationView::from_explanation(
                        "report-move-explanation",
                        &d.best,
                        &d.played,
                        &expl,
                        None,
                        None,
                    )
                    .palette(palette),
                );
            }
        } else if d.kind == "cube" {
            let bot_name = engine_display_name(&session.engine.id);
            let players = if session.human_player == 0 {
                [
                    SharedString::from(session.human_name.clone()),
                    SharedString::from(bot_name),
                ]
            } else {
                [
                    SharedString::from(bot_name),
                    SharedString::from(session.human_name.clone()),
                ]
            };
            let is_response = matches!(d.played.as_str(), "take" | "drop");
            panel = panel.child(
                CubeDecisionDetailsView::new(
                    "report-cube-details",
                    usize::try_from(d.player).unwrap_or(0),
                    is_response,
                    players,
                )
                .match_id(resolved.position.gnubg_match_id.clone())
                .evaluation(d.cube_evaluation.as_ref().map(cube_eval_to_view_data))
                .palette(palette),
            );
        }
    } else {
        panel = panel.child(div().text_meta().text_color(palette.muted).child(I18n::t(
            locale,
            "study",
            "positionUnavailable",
        )));
    }

    panel
}

fn metric_pill(
    label: &str,
    value: String,
    palette: NeonPalette,
    text: &mut ReportText,
) -> impl IntoElement + use<> {
    div()
        .v_flex()
        .gap(px(2.0))
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .bg(palette.surface_alt)
        .child(
            div()
                .text_micro()
                .text_color(palette.muted)
                .child(text.run(format!("label-{label}"), label.to_string())),
        )
        .child(
            div()
                .text_subject()
                .tabular_nums()
                .text_color(palette.text)
                .child(text.run(format!("value-{label}"), value)),
        )
}

/// Assessment source line: basis, model, the recorded reasoning effort when
/// the provider used one, and the analysis depth.
fn assessment_basis_line(
    locale: neondojo_i18n::Locale,
    model: &str,
    effort: Option<ReasoningEffort>,
    analysis_plies: Option<u32>,
) -> String {
    let mut line = format!("{} · {model}", I18n::t(locale, "match-assessment", "basis"));
    if let Some(effort) = effort {
        line.push_str(" · ");
        line.push_str(effort.as_str());
    }
    if let Some(plies) = analysis_plies {
        line.push_str(" · ");
        line.push_str(&format_ply(locale, plies));
    }
    line
}

#[cfg(test)]
mod assessment_basis_tests {
    use super::*;

    #[test]
    fn basis_line_shows_model_effort_and_depth() {
        assert_eq!(
            assessment_basis_line(
                neondojo_i18n::Locale::En,
                "gpt-6.2-sol",
                Some(ReasoningEffort::High),
                Some(3)
            ),
            "Played decisions · Recorded first attempts shown separately · gpt-6.2-sol · high · 3-ply"
        );
    }

    #[test]
    fn basis_line_omits_missing_effort_and_depth() {
        assert_eq!(
            assessment_basis_line(neondojo_i18n::Locale::En, "local-model", None, None),
            "Played decisions · Recorded first attempts shown separately · local-model"
        );
    }
}
