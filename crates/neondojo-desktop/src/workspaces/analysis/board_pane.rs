//! Center Analysis Board Pane embedding `neondojo_board::BoardView`,
//! `PreviewBoardControls` (`Before` / `Arrows` / `After`), synchronous move
//! projection via `neondojo_board::project_move`, hypothetical Dice Equity
//! preview, `MatchErrorNavigation` (`E`/`Shift+E`), Bookmark toggle,
//! Search-this-position, Copy Position ID, the place of a cube decision, and the
//! `GamePlanPanel` for **Engine data** (`facade.classify_game_plans` / `game_plan::classify`).

use super::candidate_data::{CandidatePreview, route_label};
use super::state::{ActionCb, ClickCb};
use crate::i18n::current_locale;
use crate::review::preview_controls::PreviewBoardControls;
use crate::review::score_situation_label;
use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::icons::ActionIconName;
use gpui_kit::component::{Disableable, button::Toggle};
use gpui_kit::{
    App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, base::StyledExt, div,
    prelude::FluentBuilder, px,
};
use neondojo::{
    game_plan::{GamePlan, GamePlans, classify as classify_plans_sync},
    model::Position,
    move_catalog::StoredMove,
    review_decisions::ReviewDecision,
};
use neondojo_board::{
    BoardGeometry, BoardPosition, BoardView, BoardViewMode, MovePreview, project_move,
};
use neondojo_i18n::{I18n, Locale, localize_decision};

/// Hypothetical roll preview triggered by clicking a cell in the 6×6 Dice Equity matrix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HypotheticalDicePreview {
    pub dice: [u8; 2],
    pub best_notation: String,
}

/// Active preview state rendered on `BoardView`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardPreviewState {
    pub mode: BoardViewMode,
    /// Candidate notation currently previewed (defaults to played notation when `None`).
    pub candidate: Option<CandidatePreview>,
    /// Transient hover-preview route from hovering a candidate row (overrides `candidate` while hovered).
    pub hover_candidate: Option<String>,
    /// Optional hypothetical roll preview from the 6×6 Dice Equity matrix.
    pub hypothetical_dice: Option<HypotheticalDicePreview>,
}

impl Default for BoardPreviewState {
    fn default() -> Self {
        Self {
            mode: BoardViewMode::Before,
            candidate: None,
            hover_candidate: None,
            hypothetical_dice: None,
        }
    }
}

impl BoardPreviewState {
    pub fn effective_candidate(&self) -> Option<CandidatePreview> {
        if self.hypothetical_dice.is_some() {
            return None;
        }
        self.hover_candidate
            .clone()
            .map(CandidatePreview::move_only)
            .or_else(|| self.candidate.clone())
    }

    fn effective_mode(&self) -> BoardViewMode {
        if self.mode == BoardViewMode::Before
            && (self.hover_candidate.is_some() || self.hypothetical_dice.is_some())
        {
            BoardViewMode::Arrows
        } else {
            self.mode
        }
    }

    fn projection(&self, pos: &Position) -> Option<MovePreview> {
        let board = pos.board.as_slice().try_into().ok()?;
        let (dice, route) = self.play(pos);
        (dice.len() == 2 && !route.trim().is_empty())
            .then(|| project_move(board, pos.player as u8, &dice, route))
    }

    fn play<'a>(&'a self, pos: &'a Position) -> (Vec<u8>, &'a str) {
        if let Some(hyp) = &self.hypothetical_dice {
            return (hyp.dice.to_vec(), &hyp.best_notation);
        }
        let route = self
            .hover_candidate
            .as_deref()
            .or_else(|| self.candidate.as_ref().map(|c| c.route.as_str()))
            .unwrap_or(&pos.notation);
        (
            pos.dice
                .iter()
                .filter_map(|&v| u8::try_from(v).ok())
                .collect(),
            route,
        )
    }

    pub(super) fn final_board(&self, pos: &Position) -> Option<[i32; 26]> {
        if self.effective_mode() == BoardViewMode::After
            && let Some(MovePreview::Ok { board, .. }) = self.projection(pos)
        {
            Some(board)
        } else {
            None
        }
    }

    pub fn is_custom_preview(&self) -> bool {
        self.candidate.is_some() || self.hypothetical_dice.is_some()
    }

    pub fn reset(&mut self) {
        self.candidate = None;
        self.hover_candidate = None;
        self.hypothetical_dice = None;
        self.mode = BoardViewMode::Before;
    }
}

/// Callbacks wired from `AnalysisWorkspace` into the center board pane.
#[derive(Clone)]
pub struct BoardPaneCallbacks {
    pub on_prev_move: ClickCb,
    pub on_next_move: ClickCb,
    pub on_view_mode: ActionCb<BoardViewMode>,
    pub on_reset_preview: ClickCb,
    pub on_toggle_bookmark: ActionCb<bool>,
    pub on_edit_position: ClickCb,
    pub on_search_position: ActionCb<String>,
    pub on_copy_position_id: ActionCb<String>,
    pub on_return_to_checker: ClickCb,
    pub on_open_move_notes: ClickCb,
}

/// Synchronizes `BoardView` entity state from the active position, optional cube
/// decision, and `BoardPreviewState` using synchronous `neondojo_board::project_move`.
pub fn sync_board_view(
    board_view: &Entity<BoardView>,
    position: Option<&Position>,
    cube_decision: Option<&ReviewDecision>,
    preview_state: &BoardPreviewState,
    players: [&str; 2],
    cx: &mut App,
) {
    let effective_pos = cube_decision
        .and_then(|c| c.review_position.as_ref())
        .or(position);

    let Some(pos) = effective_pos else {
        board_view.update(cx, |view, cx| {
            view.set_position(BoardPosition::default(), cx);
            view.set_preview(None, BoardViewMode::Before, cx);
            view.set_cube_offer_pending(false, cx);
            view.set_players(players[0], players[1], cx);
        });
        return;
    };

    let mut board_arr = [0i32; 26];
    for (dst, &src) in board_arr.iter_mut().zip(pos.board.iter()) {
        *dst = src;
    }
    let player_u8 = u8::try_from(pos.player).unwrap_or(0).min(1);
    let is_cube_view = cube_decision.is_some();

    let (dice, notation, move_preview, view_mode) = if is_cube_view {
        (Vec::new(), String::new(), None, BoardViewMode::Before)
    } else {
        let (dice, notation) = preview_state.play(pos);
        (
            dice,
            notation.to_owned(),
            preview_state.projection(pos),
            preview_state.effective_mode(),
        )
    };

    let cube_offer_pending =
        cube_decision.is_some_and(|c| matches!(c.decision.played.as_str(), "take" | "drop"));

    let board_pos = BoardPosition {
        board: board_arr,
        player: player_u8,
        dice,
        gnubg_match_id: pos.gnubg_match_id.clone(),
        notation,
    };

    board_view.update(cx, |view, cx| {
        view.set_players(players[0], players[1], cx);
        view.set_position(board_pos, cx);
        view.set_cube_offer_pending(cube_offer_pending, cx);
        view.set_preview(move_preview, view_mode, cx);
    });
}

/// Shows the pre-action board and cube state from a recorded move.
pub(crate) fn sync_recorded_move_board(
    board_view: &Entity<BoardView>,
    recorded: &StoredMove,
    players: [&str; 2],
    cx: &mut App,
) {
    let mut board = [0; 26];
    for (point, count) in board.iter_mut().zip(&recorded.board) {
        *point = *count;
    }
    board_view.update(cx, |view, cx| {
        view.set_position(
            BoardPosition {
                board,
                player: u8::from(recorded.player == 1),
                dice: vec![],
                notation: String::new(),
                gnubg_match_id: recorded.gnubg_match_id.clone(),
            },
            cx,
        );
        view.set_cube_offer_pending(
            recorded.notation.eq_ignore_ascii_case("take")
                || recorded.notation.eq_ignore_ascii_case("drop"),
            cx,
        );
        view.set_players(players[0], players[1], cx);
        view.set_preview(None, BoardViewMode::Before, cx);
    });
}

/// Parameters for rendering the center board pane.
pub struct BoardPaneProps<'a> {
    pub width_px: f32,
    pub board_view: Entity<BoardView>,
    pub position: Option<&'a Position>,
    pub recorded_move: Option<&'a StoredMove>,
    pub cube_decision: Option<&'a ReviewDecision>,
    /// Game, move and player of the cube decision, and what was played.
    pub cube_caption: Option<(String, String)>,
    /// A test asks for the decision, so the board must not tell it.
    pub hides_answer: bool,
    /// The move on the board, as the list and the answer write it. A move of another engine
    /// keeps the caption of its preview.
    pub move_name: Option<String>,
    pub preview: &'a BoardPreviewState,
    pub players: [SharedString; 2],
    pub bookmarked: bool,
    pub bookmark_busy: bool,
    pub can_prev_move: bool,
    pub can_next_move: bool,
    pub copied_feedback: bool,
    pub callbacks: BoardPaneCallbacks,
    pub palette: NeonPalette,
}

/// Classifies game plans synchronously for a board slice (using `BackendFacade`
/// when connected or direct `neondojo::game_plan::classify` when offline/headless).
pub fn compute_game_plans(
    board: &[i32],
    facade: Option<&neondojo::facade::BackendFacade>,
) -> Option<GamePlans> {
    let arr: &[i32; 26] = board.try_into().ok()?;
    if let Some(f) = facade {
        f.classify_game_plans(arr).ok()
    } else {
        classify_plans_sync(arr).ok()
    }
}

/// Renders the center Analysis board column.
pub fn render_board_pane(props: BoardPaneProps<'_>, cx: &App) -> impl IntoElement {
    let locale = current_locale(cx);
    let p = props.palette;
    let effective_pos = props
        .cube_decision
        .and_then(|c| c.review_position.as_ref())
        .or(props.position);

    let board_ids = props
        .recorded_move
        .map(|mv| (&mv.position_id, &mv.gnubg_match_id))
        .or_else(|| effective_pos.map(|pos| (&pos.position_id, &pos.gnubg_match_id)));
    let pos_id_text = board_ids.map(|(position_id, _)| position_id.clone());
    let player_idx = effective_pos
        .map(|pos| usize::try_from(pos.player).unwrap_or(0).min(1))
        .unwrap_or(0);
    let effective_candidate = props.preview.effective_candidate();
    let preview_move_label = if let Some(hyp) = &props.preview.hypothetical_dice {
        Some(format!(
            "{}–{}: {}",
            hyp.dice[0],
            hyp.dice[1],
            route_label(locale, &hyp.best_notation)
        ))
    } else if props.move_name.is_some() {
        props.move_name.clone()
    } else if let Some(cand) = &effective_candidate {
        Some(cand.caption(locale))
    } else {
        effective_pos
            .filter(|_| props.cube_decision.is_none())
            .map(|pos| route_label(locale, &pos.notation))
    };

    let mut root = div()
        .id("analysis-board-pane")
        .v_flex()
        .w(px(props.width_px))
        .h_full()
        .flex_shrink_0()
        .gap(px(8.0))
        .p(px(10.0))
        .bg(p.bg)
        .overflow_y_scroll()
        .test_support();

    // Top controls row: Move steppers + Error navigation (E / Shift+E) + utility actions.
    // Kept unconditionally at the top of the board column so the board canvas Y-coordinate
    // never jumps when switching between Checker and Cube decisions.
    let on_prev = props.callbacks.on_prev_move.clone();
    let on_next = props.callbacks.on_next_move.clone();
    let on_bookmark = props.callbacks.on_toggle_bookmark.clone();
    let on_search = props.callbacks.on_search_position.clone();
    let on_copy = props.callbacks.on_copy_position_id.clone();

    let nav_row =
        div()
            .id("analysis-board-nav-bar")
            .test_support()
            .h_flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(6.0))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        ActionButton::new("board-prev-move")
                            .icon(ActionIconName::Back)
                            .dense_nav()
                            .tooltip(I18n::t(locale, "board-review", "previousDecision"))
                            .shortcut("Left")
                            .disabled(!props.can_prev_move)
                            .palette(p)
                            .on_click(move |ev, w, cx| on_prev(ev, w, cx)),
                    )
                    .child(
                        ActionButton::new("board-next-move")
                            .icon(ActionIconName::Next)
                            .dense_nav()
                            .tooltip(I18n::t(locale, "board-review", "nextDecision"))
                            .shortcut("Right")
                            .disabled(!props.can_next_move)
                            .palette(p)
                            .on_click(move |ev, w, cx| on_next(ev, w, cx)),
                    ),
            )
            .child(div().h_flex().items_center().gap(px(4.0)).when_some(
                pos_id_text,
                |el, pid_str| {
                    let search_id = pid_str.clone();
                    let copy_id = pid_str;
                    let s_cb = on_search.clone();
                    let c_cb = on_copy.clone();
                    let b_cb = on_bookmark.clone();
                    el.child(
                        Toggle::new("board-bookmark-btn")
                            .icon(if props.bookmarked {
                                ActionIconName::Unbookmark
                            } else {
                                ActionIconName::Bookmark
                            })
                            .checked(props.bookmarked)
                            .disabled(props.bookmark_busy || props.position.is_none())
                            .tooltip(format!(
                                "{} (B)",
                                if props.bookmarked {
                                    I18n::t(locale, "position-bookmark", "remove")
                                } else {
                                    I18n::t(locale, "position-bookmark", "save")
                                }
                            ))
                            .on_click(move |&checked, w, cx| b_cb(checked, w, cx)),
                    )
                    .when(
                        props.position.is_some() && props.cube_decision.is_none(),
                        |el| {
                            let edit = props.callbacks.on_edit_position.clone();
                            el.child(
                                ActionButton::new("board-edit-position-btn")
                                    .icon(ActionIconName::Edit)
                                    .dense_nav()
                                    .tooltip(I18n::t(locale, "position-editor", "edit"))
                                    .palette(p)
                                    .on_click(move |ev, window, cx| edit(ev, window, cx)),
                            )
                        },
                    )
                    .child(
                        ActionButton::new("board-search-pos-btn")
                            .icon(ActionIconName::Search)
                            .dense_nav()
                            .tooltip(I18n::t(locale, "workspace", "findPosition"))
                            .palette(p)
                            .on_click(move |_, w, cx| s_cb(search_id.clone(), w, cx)),
                    )
                    .child(
                        ActionButton::new("board-copy-pos-id-btn")
                            .icon(ActionIconName::Copy)
                            .dense_nav()
                            .tooltip(if props.copied_feedback {
                                I18n::t(locale, "library", "copied").to_string()
                            } else {
                                format!(
                                    "{}: {}",
                                    I18n::t(locale, "library", "copy"),
                                    I18n::t(locale, "app", "app.positionId")
                                )
                            })
                            .shortcut("Cmd+Shift+C")
                            .variant(if props.copied_feedback {
                                ActionButtonVariant::Primary
                            } else {
                                ActionButtonVariant::Default
                            })
                            .palette(p)
                            .on_click(move |_, w, cx| c_cb(copy_id.clone(), w, cx)),
                    )
                },
            ));

    root = root.child(nav_row);

    // Embedded GPU BoardView canvas (scales proportionally with pane width up to natural aspect ratio)
    let aspect_h = props.width_px / BoardGeometry::BuiltIn.aspect_ratio();
    let min_board_h = (aspect_h * 0.55).clamp(240.0, 460.0);
    root = root.child(
        div()
            .id("analysis-board-canvas-frame")
            .test_support()
            .w_full()
            .flex_1()
            .min_h(px(min_board_h))
            .max_h(px(aspect_h))
            .rounded(px(8.0))
            .overflow_hidden()
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(props.board_view),
    );

    // Bottom preview/action slot (directly beneath the board canvas so the board never jumps):
    // Checker mode shows PreviewBoardControls; Cube mode shows the compact cube summary banner.
    if let Some((place, played)) = props.cube_caption {
        let on_back = props.callbacks.on_return_to_checker.clone();
        let on_notes = props.callbacks.on_open_move_notes.clone();
        let headline = if props.hides_answer {
            place
        } else {
            format!("{place} · {}", localize_decision(locale, &played))
        };

        root = root.child(
            div()
                .id("analysis-cube-caption")
                .test_support()
                .aria_label(headline.clone())
                .h_flex()
                .flex_wrap()
                .flex_none()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(6.0))
                .bg(p.surface)
                .border_1()
                .border_color(p.border)
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(headline),
                )
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(
                            ActionButton::new("cube-banner-notes")
                                .label(I18n::t(locale, "annotation", "moveNotes"))
                                .icon(ActionIconName::Notes)
                                .palette(p)
                                .on_click(move |ev, w, cx| on_notes(ev, w, cx)),
                        )
                        .child(
                            ActionButton::new("cube-banner-back")
                                .label(I18n::t(locale, "board-review", "returnToMove"))
                                .icon(ActionIconName::Back)
                                .palette(p)
                                .on_click(move |ev, w, cx| on_back(ev, w, cx)),
                        ),
                ),
        );
    } else if effective_pos.is_some() && !props.hides_answer {
        let on_mode = props.callbacks.on_view_mode.clone();
        let on_reset = props.callbacks.on_reset_preview.clone();
        let mut controls =
            PreviewBoardControls::new("analysis-preview-controls", props.preview.effective_mode())
                .can_reset(props.preview.is_custom_preview())
                .bracket_shortcuts(true)
                .palette(p)
                .on_mode(move |mode, w, cx| on_mode(mode, w, cx))
                .on_reset(move |ev, w, cx| on_reset(ev, w, cx));
        if let Some(mv_label) = preview_move_label {
            controls = controls.preview_summary(props.players[player_idx].clone(), mv_label);
        }
        root = root.child(controls);
    }

    // Compact Score / Away / Crawford / ScoreSituation badge strip
    if let Some((_, match_id)) = board_ids {
        let ctx_opt = neondojo::cube_context::cube_context(match_id, player_idx as i32).ok();
        let mut ctx_badges = div()
            .id("analysis-board-score-strip")
            .test_support()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(5.0));
        if let Some(ctx) = ctx_opt {
            if let Some(away) = ctx.away {
                ctx_badges = ctx_badges.child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(p.surface_alt)
                        .text_micro()
                        .tabular_nums()
                        .text_color(p.text)
                        .child(format!(
                            "{}–{} ({}a/{}a)",
                            ctx.scores[0], ctx.scores[1], away[0], away[1]
                        )),
                );
                if ctx.crawford {
                    ctx_badges = ctx_badges.child(
                        div()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(p.warning_bg)
                            .text_micro()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.warning_text)
                            .child(I18n::t(locale, "review-statistics", "crawford")),
                    );
                } else if ctx.post_crawford {
                    ctx_badges = ctx_badges.child(
                        div()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(p.surface_alt)
                            .text_micro()
                            .text_color(p.muted)
                            .child(I18n::t(locale, "cube-context", "postCrawford")),
                    );
                }
            } else {
                ctx_badges = ctx_badges.child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(p.surface_alt)
                        .text_micro()
                        .text_color(p.muted)
                        .child(I18n::t(locale, "app", "common.moneyGame")),
                );
            }
            if let Some(sit) = ctx.score_situation {
                ctx_badges = ctx_badges.child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(p.selected)
                        .text_micro()
                        .text_color(p.accent)
                        .child(score_situation_label(locale, sit)),
                );
            }
        }
        root = root.child(ctx_badges);
    }

    if props.cube_decision.is_none()
        && let Some(pos) = effective_pos
        && let Some(after) = props.preview.final_board(pos)
        && let Ok(before) = <&[i32; 26]>::try_from(pos.board.as_slice())
    {
        let pips = neondojo_rules::backgammon::board::pip_counts;
        let (start, end) = (pips(before), pips(&after));
        let changed = (1..=24)
            .filter(|&i| before[i] != after[i])
            .map(|i| (if player_idx == 0 { i } else { 25 - i }).to_string())
            .collect::<Vec<_>>()
            .join(", ");
        root = root.child(
            div()
                .id("analysis-final-diff")
                .test_support()
                .text_meta()
                .text_color(p.text)
                .child(format!(
                    "{} · {}    Δ {} {:+}  /  {} {:+}",
                    I18n::t(locale, "candidate", "changed"),
                    changed,
                    props.players[0],
                    end[0] - start[0],
                    props.players[1],
                    end[1] - start[1]
                )),
        );
    }
    // Validate projection errors subtly if any
    if let Some(pos) = effective_pos
        && props.cube_decision.is_none()
        && let Some(cand) = effective_candidate.as_ref().map(|c| c.route.as_str())
        && let Ok(board_arr) = <&[i32; 26]>::try_from(pos.board.as_slice())
    {
        let d: Vec<u8> = pos
            .dice
            .iter()
            .filter_map(|&v| u8::try_from(v).ok())
            .collect();
        let player_u8 = u8::try_from(pos.player).unwrap_or(0).min(1);
        if d.len() == 2
            && let MovePreview::Unavailable(reason) = project_move(board_arr, player_u8, &d, cand)
        {
            root = root.child(
                div()
                    .text_micro()
                    .text_color(p.warning_text)
                    .child(I18n::format(
                        locale,
                        "board-review",
                        "previewUnavailable",
                        &[("reason", reason.into())],
                    )),
            );
        }
    }

    root
}

pub(super) fn render_game_plan_panel(
    plans: &GamePlans,
    players: &[SharedString; 2],
    p: NeonPalette,
    locale: Locale,
) -> impl IntoElement {
    let white_label = game_plan_label(locale, plans.white);
    let black_label = game_plan_label(locale, plans.black);
    div()
        .id("analysis-game-plan-panel")
        .test_support()
        .h_flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .child(
            div()
                .text_meta()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted)
                .child(I18n::t(locale, "game-plan", "title")),
        )
        .child(
            div()
                .h_flex()
                .items_center()
                .gap(px(12.0))
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_micro()
                                .text_color(p.muted)
                                .child(format!("{}:", players[0])),
                        )
                        .child(
                            div()
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(p.surface_alt)
                                .text_micro()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.text)
                                .child(white_label),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_micro()
                                .text_color(p.muted)
                                .child(format!("{}:", players[1])),
                        )
                        .child(
                            div()
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(p.surface_alt)
                                .text_micro()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.text)
                                .child(black_label),
                        ),
                ),
        )
}

fn game_plan_label(locale: Locale, plan: GamePlan) -> &'static str {
    let key = match plan {
        GamePlan::Opening => "opening",
        GamePlan::PureRace => "pure_race",
        GamePlan::Racing => "racing",
        GamePlan::Attacking => "attacking",
        GamePlan::Priming => "priming",
        GamePlan::Anchoring => "anchoring",
    };
    I18n::t(locale, "game-plan", key)
}
