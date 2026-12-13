//! Play match move history panel and version-pinned history review toolbar.
//!
//! Responsibilities:
//! - Reuses `crate::review::move_history_row::MoveHistoryRow` and `PreviewBoardControls`.
//! - Maps `rated_decisions(&session.decisions)` preferring checker decisions over
//!   cube decisions at the same `history_index`.
//! - Renders `GameResultSummaryView` after a completed game.
//! - Version-pins history snapshot reads (`session_id`, `version`) so `Escape`
//!   always returns cleanly to the live board preserving uncommitted local steps.

use crate::i18n::current_locale;
use crate::review::move_history_row::{AssessmentSource, MoveAssessmentBadge, MoveHistoryRow};
use crate::review::preview_controls::board_view_radios;
use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::icons::ActionIconName;
use crate::workspaces::play::dialogs::{GameResultSummaryView, PlayArgCallback, PlayVoidCallback};
use crate::workspaces::play::interruption::parse_play_severity;
use gpui_kit::{
    AnyElement, App, ClickEvent, FontWeight, InteractiveElement, IntoElement, ParentElement,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    base::StyledExt, div, prelude::FluentBuilder, px,
};
use neondojo::play::{
    PlayDecision, PlayHistory, PlayHistorySnapshot, PlayHistorySnapshots, PlayPhase, PlaySession,
};
use neondojo_board::BoardViewMode;
use neondojo_i18n::{I18n, format_decimal, format_int, format_ply, localize_decision};
use std::collections::HashMap;
use std::rc::Rc;
use uuid::Uuid;

/// Returns the first `session.history` index shown in the live Move History panel.
///
/// Both point matches and money games clear the live Move History panel whenever
/// a new game starts, showing only moves from the current game onward so each
/// game begins at move 1.
pub fn visible_history_start(session: &PlaySession) -> usize {
    if session.game_no <= 1 {
        return 0;
    }
    if let Some(prev) = session
        .game_results
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter(|g| g.game_no < session.game_no)
        .max_by_key(|g| (g.game_no, g.history_index))
    {
        return (prev.history_index + 1).min(session.history.len());
    }
    if matches!(
        session.phase,
        PlayPhase::OpeningRoll | PlayPhase::OpeningResult
    ) {
        return session.history.len();
    }
    0
}

fn history_entry_eq(a: &PlayHistory, b: &PlayHistory) -> bool {
    a.player == b.player && a.dice == b.dice && a.notation == b.notation
}

/// Returns true when the live Move History list should auto-scroll to its newest
/// entry (session/game switch, a human or bot move added/replaced/taken back, or
/// a newly recorded game result summary).
pub fn should_autofocus_history(
    previous: Option<&PlaySession>,
    next: &PlaySession,
    same_session: bool,
    same_game: bool,
) -> bool {
    let Some(prev) = previous else {
        return true;
    };
    if !same_session || !same_game {
        return true;
    }
    let prev_start = visible_history_start(prev);
    let next_start = visible_history_start(next);
    if prev_start != next_start {
        return true;
    }
    let prev_visible = prev.history.get(prev_start..).unwrap_or(&[]);
    let next_visible = next.history.get(next_start..).unwrap_or(&[]);
    if prev_visible.len() != next_visible.len() {
        return true;
    }
    match (prev_visible.last(), next_visible.last()) {
        (Some(a), Some(b)) if !history_entry_eq(a, b) => return true,
        (Some(_), None) | (None, Some(_)) => return true,
        _ => {}
    }
    let prev_results = prev.game_results.as_deref().unwrap_or(&[]).len();
    let next_results = next.game_results.as_deref().unwrap_or(&[]).len();
    prev_results != next_results
}

/// Version-pinned historical turn inspection state.
#[derive(Debug, Clone)]
pub struct PlayHistoryReviewState {
    selected: Option<(Uuid, i64, usize)>,
    view: BoardViewMode,
    // The board and workspace share only the immutable positions, not selection or mode.
    cache: Option<Rc<PlayHistorySnapshots>>,
    loading_key: Option<(Uuid, i64)>,
    error: Option<(Uuid, i64, String)>,
}

impl Default for PlayHistoryReviewState {
    fn default() -> Self {
        Self {
            selected: None,
            view: BoardViewMode::Arrows,
            cache: None,
            loading_key: None,
            error: None,
        }
    }
}

impl PlayHistoryReviewState {
    /// Returns true if a history entry belonging to the current session/version is selected.
    pub fn is_active(&self, session: Option<&PlaySession>) -> bool {
        self.selected_index(session).is_some()
    }

    pub fn selected_index(&self, session: Option<&PlaySession>) -> Option<usize> {
        let session = session?;
        let (id, ver, idx) = self.selected?;
        let start = visible_history_start(session);
        if id == session.id && ver == session.version && idx >= start && idx < session.history.len()
        {
            Some(idx)
        } else {
            None
        }
    }

    pub fn view_mode(&self) -> BoardViewMode {
        self.view
    }

    /// Only checker turns support arrow overlays; cube/resign turns fall back to `After`.
    pub fn effective_view_mode(&self, session: Option<&PlaySession>) -> BoardViewMode {
        let is_checker = self
            .entry(session)
            .is_some_and(|snapshot| snapshot.kind == "checker");
        if !is_checker && self.view == BoardViewMode::Arrows {
            BoardViewMode::After
        } else {
            self.view
        }
    }

    pub fn set_view_mode(&mut self, mode: BoardViewMode) {
        self.view = mode;
    }

    pub fn select(&mut self, session: &PlaySession, index: usize) -> bool {
        let start = visible_history_start(session);
        if index < start || index >= session.history.len() {
            return false;
        }
        self.selected = Some((session.id, session.version, index));
        true
    }

    /// Exits history review without touching live uncommitted checker steps.
    pub fn reset(&mut self) -> bool {
        self.selected.take().is_some()
    }

    pub fn has_cached_for(&self, session: &PlaySession) -> bool {
        self.cache.as_ref().is_some_and(|c| {
            c.session_id == session.id
                && c.version == session.version
                && c.items.len() == session.history.len()
        })
    }

    pub fn mark_loading(&mut self, session: &PlaySession) {
        self.loading_key = Some((session.id, session.version));
        self.error = None;
    }

    pub fn set_snapshots(&mut self, snapshots: PlayHistorySnapshots) {
        self.loading_key = None;
        self.error = None;
        self.cache = Some(Rc::new(snapshots));
    }

    pub fn set_error(&mut self, session_id: Uuid, version: i64, message: String) {
        self.loading_key = None;
        self.error = Some((session_id, version, message));
    }

    pub fn is_loading(&self, session: Option<&PlaySession>) -> bool {
        let Some(session) = session else {
            return false;
        };
        self.selected_index(Some(session)).is_some()
            && self.entry(Some(session)).is_none()
            && self.loading_key == Some((session.id, session.version))
    }

    pub fn error_message(&self, session: Option<&PlaySession>) -> Option<&str> {
        let session = session?;
        let (id, ver, msg) = self.error.as_ref()?;
        if *id == session.id && *ver == session.version && self.is_active(Some(session)) {
            Some(msg.as_str())
        } else {
            None
        }
    }

    pub fn entry(&self, session: Option<&PlaySession>) -> Option<&PlayHistorySnapshot> {
        let session = session?;
        let idx = self.selected_index(Some(session))?;
        let cache = self.cache.as_ref()?;
        if cache.session_id == session.id && cache.version == session.version {
            cache.items.get(idx)
        } else {
            None
        }
    }
}

fn is_checker_decision(decision: &PlayDecision) -> bool {
    matches!(
        decision.original_action.as_deref(),
        Some("move") | Some("pass")
    )
}

/// Maps each `history_index` to its rating decision, preferring checker play
/// over cube decision on the same row.
pub fn rated_decisions(decisions: &[PlayDecision]) -> HashMap<usize, &PlayDecision> {
    let mut rated: HashMap<usize, &PlayDecision> = HashMap::new();
    for decision in decisions {
        if decision.first_loss.is_none() {
            continue;
        }
        let idx = decision.history_index;
        let replace = match rated.get(&idx) {
            None => true,
            Some(existing) => is_checker_decision(decision) && !is_checker_decision(existing),
        };
        if replace {
            rated.insert(idx, decision);
        }
    }
    rated
}

/// Short display engine label matching `shortEngineLabel`.
pub fn short_engine_label(engine_version: Option<&str>) -> String {
    let Some(raw) = engine_version else {
        return "GNUbg".to_string();
    };
    let lower = raw.to_ascii_lowercase();
    if lower.contains("neongammon") {
        "NeonGammon".to_string()
    } else if lower.contains("tachiai") {
        "TachiAI".to_string()
    } else if lower.contains("puretd") {
        "PureTD".to_string()
    } else if lower.contains("gnubg") || lower.contains("gnu") {
        "GNUbg".to_string()
    } else {
        raw.split_whitespace().next().unwrap_or("GNUbg").to_string()
    }
}

/// Callbacks for [`render_play_history_panel`].
#[derive(Clone)]
pub struct PlayHistoryCallbacks {
    pub on_select: PlayArgCallback<usize>,
    pub on_export_sgf: PlayVoidCallback,
    pub on_open_learning_review: PlayVoidCallback,
    pub on_open_study_report: PlayArgCallback<Uuid>,
    pub on_toggle_collapsed: PlayVoidCallback,
}

/// Icon for the collapse toggle: a side-panel glyph beside the board, a
/// disclosure chevron when the panel sits below the board in narrow windows.
fn history_toggle_icon(collapsed: bool, narrow: bool) -> ActionIconName {
    match (narrow, collapsed) {
        (false, false) => ActionIconName::PanelClose,
        (false, true) => ActionIconName::PanelOpen,
        (true, false) => ActionIconName::Collapse,
        (true, true) => ActionIconName::Expand,
    }
}

/// Renders the move history column: the full scrollable list, or when
/// `collapsed`, a slim rail (beside the board) or header row (below it).
#[allow(clippy::too_many_arguments)]
pub fn render_play_history_panel(
    session: &PlaySession,
    white_name: &str,
    black_name: &str,
    selected_index: Option<usize>,
    scroll_handle: &ScrollHandle,
    disabled: bool,
    show_decisions: bool,
    show_review_actions: bool,
    paused: bool,
    narrow: bool,
    collapsed: bool,
    palette: NeonPalette,
    cb: PlayHistoryCallbacks,
    cx: &App,
) -> AnyElement {
    let locale = current_locale(cx);
    let p = palette;
    let start = visible_history_start(session);
    let visible_history = session.history.get(start..).unwrap_or(&[]);
    let total_turns = visible_history.len();
    let count_text = format_int(locale, total_turns as i64);
    let count = div()
        .id("play-history-count")
        .test_support()
        .aria_label(count_text.clone())
        .text_meta()
        .tabular_nums()
        .text_color(p.muted)
        .child(count_text);
    let toggle = {
        let on_toggle = cb.on_toggle_collapsed.clone();
        let key = if collapsed {
            "expandHistory"
        } else {
            "collapseHistory"
        };
        ActionButton::new("play-history-toggle")
            .icon(history_toggle_icon(collapsed, narrow))
            .tooltip(I18n::t(locale, "play", key))
            .compact()
            .ghost()
            .palette(p)
            .on_click(move |_: &ClickEvent, window, cx| on_toggle(window, cx))
    };
    let panel = div()
        .id("play-history-panel")
        .test_support()
        .v_flex()
        .flex_shrink_0()
        .rounded(px(8.0))
        .border_1()
        .border_color(p.border)
        .bg(p.surface);

    if collapsed && !narrow {
        // A slim rail beside the board keeps only the toggle and move count,
        // so the board takes the freed width.
        return panel
            .h_full()
            .items_center()
            .gap(px(8.0))
            .p(px(4.0))
            .child(toggle)
            .child(count)
            .into_any_element();
    }

    let header = div()
        .h_flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .text_panel()
                .text_color(p.text)
                .child(I18n::t(locale, "play", "history")),
        )
        .child(
            div()
                .h_flex()
                .items_center()
                .gap(px(4.0))
                .child(count)
                .child(toggle),
        );

    if collapsed {
        // Below the board in narrow windows only the header row remains.
        return panel
            .w_full()
            .px(px(12.0))
            .py(px(4.0))
            .child(header)
            .into_any_element();
    }

    let current = selected_index.or_else(|| {
        visible_history
            .len()
            .checked_sub(1)
            .map(|offset| start + offset)
    });
    let rated = if show_decisions {
        rated_decisions(&session.decisions)
    } else {
        HashMap::new()
    };
    let results: HashMap<usize, &neondojo::model::GameResult> = session
        .game_results
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|entry| (entry.history_index, &entry.result))
        .collect();
    let engine_label =
        short_engine_label(session.engine_snapshots.analysis.engine_version.as_deref());
    let depth_label = format_ply(locale, session.analysis_plies.max(1) as u32);

    struct PreparedHistoryItem {
        row_id: SharedString,
        note_id: SharedString,
        result_id: SharedString,
        index: usize,
        display_index: usize,
        player_u8: u8,
        player_name: SharedString,
        notation: String,
        dice: Vec<u8>,
        assessment: Option<MoveAssessmentBadge>,
        selected: bool,
        corrected_note: Option<String>,
        game_result: Option<neondojo::model::GameResult>,
    }

    let session_id = session.id;
    let prepared: Vec<PreparedHistoryItem> = visible_history
        .iter()
        .enumerate()
        .map(|(display_index, turn)| {
            let index = start + display_index;
            let decision = rated.get(&index).copied();
            let assessment = decision.and_then(|d| {
                let loss = d.loss.or(d.first_loss)?;
                let sev_str = d.severity.as_deref().or(d.first_severity.as_deref())?;
                Some(MoveAssessmentBadge {
                    equity_loss: loss,
                    severity: parse_play_severity(Some(sev_str)),
                    source: AssessmentSource::Engine,
                    engine: SharedString::from(engine_label.clone()),
                    depth: Some(SharedString::from(depth_label.clone())),
                })
            });
            let player_u8 = u8::try_from(turn.player).unwrap_or(0).min(1);
            let pname = if player_u8 == 0 {
                white_name
            } else {
                black_name
            };
            let dice: Vec<u8> = turn
                .dice
                .iter()
                .filter_map(|&d| u8::try_from(d).ok().filter(|&v| (1..=6).contains(&v)))
                .collect();
            let corrected_note = decision.and_then(|d| {
                let orig = d.original_notation.as_deref()?;
                let final_n = d.notation.as_deref()?;
                if orig == final_n {
                    return None;
                }
                let loss_part = d
                    .first_loss
                    .map(|l| format!(" · {}", format_decimal(locale, l, 3, 3)))
                    .unwrap_or_default();
                Some(format!(
                    "{}: {}{}",
                    I18n::t(locale, "play-mode", "first"),
                    localize_decision(locale, orig),
                    loss_part
                ))
            });
            let game_result = results.get(&index).copied().cloned();
            PreparedHistoryItem {
                row_id: SharedString::from(format!("play-history-row-{session_id}-{index}")),
                note_id: SharedString::from(format!("play-history-note-{session_id}-{index}")),
                result_id: SharedString::from(format!("play-history-result-{session_id}-{index}")),
                index,
                display_index,
                player_u8,
                player_name: SharedString::from(pname.to_string()),
                notation: turn.notation.clone(),
                dice,
                assessment,
                selected: current == Some(index),
                corrected_note,
                game_result,
            }
        })
        .collect();

    let on_select = cb.on_select.clone();
    // Use a standard scrollable vertical flex container instead of `uniform_list`
    // because rows with a retry note (`corrected_note`) or `GameResultSummaryView`
    // are taller than a plain `MoveHistoryRow` and would overflow fixed-height slots.
    let list = div()
        .id("play-history-list")
        .test_support()
        .v_flex()
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .track_scroll(scroll_handle)
        .pr(px(4.0))
        .children(prepared.into_iter().map(|entry| {
            let select_cb = on_select.clone();
            let turn_idx = entry.index;
            let mut row = MoveHistoryRow::new(
                entry.row_id,
                format!("{}", entry.display_index + 1),
                entry.player_u8,
                entry.player_name,
                entry.notation,
            )
            .dice(entry.dice)
            .assessment(entry.assessment)
            .selected(entry.selected)
            .palette(p);

            if !disabled {
                row =
                    row.on_click(move |_: &ClickEvent, window, cx| select_cb(turn_idx, window, cx));
            }

            div()
                .w_full()
                .flex_shrink_0()
                .v_flex()
                .gap(px(4.0))
                .pb(px(4.0))
                .child(row)
                .when_some(entry.corrected_note, |this, note| {
                    this.child(
                        div()
                            .id(entry.note_id)
                            .test_support()
                            .pl(px(36.0))
                            .text_micro()
                            .tabular_nums()
                            .text_color(p.muted)
                            .child(note),
                    )
                })
                .when_some(entry.game_result, |this, res| {
                    this.child(
                        GameResultSummaryView::new(
                            entry.result_id,
                            res,
                            white_name.to_string(),
                            black_name.to_string(),
                        )
                        .palette(p),
                    )
                })
        }));

    let on_export = cb.on_export_sgf.clone();
    let on_review = cb.on_open_learning_review.clone();
    let on_study = cb.on_open_study_report.clone();
    let study_match_id = session.library_match_id;

    panel
        .when(narrow, |el| el.w_full().h(gpui_kit::relative(0.25)))
        .when(!narrow, |el| {
            el.w(gpui_kit::relative(0.18))
                .min_w(px(220.0))
                .max_w(px(360.0))
                .h_full()
        })
        .gap(px(8.0))
        .p(px(12.0))
        .child(header.pb(px(6.0)).border_b_1().border_color(p.border))
        .child(list)
        .child(
            div()
                .h_flex()
                .items_center()
                .gap(px(6.0))
                .pt(px(8.0))
                .border_t_1()
                .border_color(p.border)
                .child(
                    ActionButton::new("play-history-export-sgf")
                        .icon(ActionIconName::Export)
                        .tooltip(I18n::t(locale, "play", "export"))
                        .compact()
                        .disabled(disabled)
                        .palette(p)
                        .on_click(move |_: &ClickEvent, window, cx| on_export(window, cx)),
                )
                .when(show_review_actions, |this| {
                    this.child(
                        ActionButton::new("play-history-learning-review")
                            .icon(ActionIconName::Analysis)
                            .tooltip(I18n::t(locale, "play-mode", "reviewTooltip"))
                            .label(I18n::t(locale, "play-mode", "review"))
                            .disabled(disabled || (paused && session.review.is_none()))
                            .palette(p)
                            .on_click(move |_: &ClickEvent, window, cx| on_review(window, cx)),
                    )
                    .when_some(study_match_id, |inner, mid| {
                        inner.child(
                            ActionButton::new("play-history-open-study-report")
                                .icon(ActionIconName::Open)
                                .tooltip(I18n::t(locale, "study", "open"))
                                .compact()
                                .disabled(disabled)
                                .palette(p)
                                .on_click(move |_: &ClickEvent, window, cx| {
                                    on_study(mid, window, cx);
                                }),
                        )
                    })
                }),
        )
        .into_any_element()
}

/// Renders the version-pinned board-top review toolbar.
#[allow(clippy::too_many_arguments)]
pub fn render_play_history_review_toolbar(
    review: &PlayHistoryReviewState,
    session: &PlaySession,
    palette: NeonPalette,
    on_return: PlayVoidCallback,
    on_mode: PlayArgCallback<BoardViewMode>,
    on_retry: PlayVoidCallback,
    cx: &App,
) -> Option<AnyElement> {
    let index = review.selected_index(Some(session))?;
    let locale = current_locale(cx);
    let p = palette;
    let entry = review.entry(Some(session));
    let view = review.effective_view_mode(Some(session));
    let loading = review.is_loading(Some(session));
    let error = review.error_message(Some(session)).map(str::to_string);

    let display_index = index.saturating_sub(visible_history_start(session));
    let mut heading = format!(
        "{} {}",
        I18n::t(locale, "play", "reviewing"),
        format_int(locale, (display_index + 1) as i64)
    );
    if let Some(snap) = entry {
        heading.push_str(&format!(
            " · {} {}",
            I18n::t(locale, "play", "game"),
            format_int(locale, i64::from(snap.game_no))
        ));
    }

    let mode_strip = entry.map(|snap| {
        board_view_radios(
            "play-history-review-modes",
            locale,
            view,
            snap.kind == "checker",
            Some(on_mode),
        )
    });

    Some(
        div()
            .id("play-history-review-toolbar")
            .test_support()
            .v_flex()
            .gap(px(8.0))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.accent)
            .bg(p.surface)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .id("play-history-review-heading")
                            .test_support()
                            .aria_label(heading.clone())
                            .text_panel()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(heading),
                    )
                    .child(
                        ActionButton::new("play-review-return-live")
                            .icon(ActionIconName::Resume)
                            .label(I18n::t(locale, "play", "returnToGame"))
                            .shortcut("Escape")
                            .primary()
                            .palette(p)
                            .on_click(move |_: &ClickEvent, window, cx| on_return(window, cx)),
                    ),
            )
            .when(loading, |this| {
                this.child(div().text_meta().text_color(p.muted).child(I18n::t(
                    locale,
                    "play",
                    "loadingHistory",
                )))
            })
            .when_some(error, |this, err| {
                let on_retry = on_retry.clone();
                this.child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(p.danger_bg)
                        .text_color(p.danger_text)
                        .child(
                            div().text_meta().child(format!(
                                "{} {err}",
                                I18n::t(locale, "play", "historyError")
                            )),
                        )
                        .child(
                            ActionButton::new("play-review-retry")
                                .icon(ActionIconName::Refresh)
                                .label(I18n::t(locale, "play", "retry"))
                                .palette(p)
                                .on_click(move |_: &ClickEvent, window, cx| on_retry(window, cx)),
                        ),
                )
            })
            .when_some(mode_strip, |this, strip| this.child(strip))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::short_engine_label;

    #[test]
    fn engine_labels_tell_the_neongammon_runtimes_apart() {
        assert_eq!(short_engine_label(None), "GNUbg");
        assert_eq!(
            short_engine_label(Some("NeonGammon 4.1.0; model abcd")),
            "NeonGammon"
        );
        assert_eq!(
            short_engine_label(Some("NeonGammon 4.1.0; model abcd")),
            "NeonGammon"
        );
        assert_eq!(
            short_engine_label(Some("NeonGammon (native) 4.1.0; model abcd")),
            "NeonGammon"
        );
        assert_eq!(short_engine_label(Some("gnubg 1.08.003")), "GNUbg");
    }
}
