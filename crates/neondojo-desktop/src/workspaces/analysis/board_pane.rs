//! The board in the middle of **Analysis** with the decision above it and the choice of
//! view below it, synchronous move projection via `neondojo_board::project_move`, the
//! hypothetical Dice Equity preview, and the `GamePlanPanel` for **Engine data**
//! (`facade.classify_game_plans` / `game_plan::classify`).

use super::board_views::{BoardHeading, BoardShows};
use super::candidate_data::CandidatePreview;
use super::state::ActionCb;
use crate::i18n::current_locale;
use crate::theme::{CONTROL_HEIGHT, NeonPalette, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::choice::{Choice, ChoiceGroup};
use crate::ui::icons::ActionIconName;
use crate::ui::radio_navigation::navigable_radio;
use gpui_kit::{
    App, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, base::StyledExt,
    component::tooltip::Tooltip, div, px,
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
use neondojo_i18n::{I18n, Locale, Param};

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

    pub(super) fn effective_mode(&self) -> BoardViewMode {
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
    pub on_show: ActionCb<BoardShows>,
    /// Goes to the next mistake, or back to the previous one.
    pub on_step_mistake: ActionCb<bool>,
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
    pub heading: Option<BoardHeading>,
    /// The checker play on the board. A cube decision has none.
    pub play: Option<&'a Position>,
    pub preview: &'a BoardPreviewState,
    /// The views this decision has. A test hides all three.
    pub choices: Option<Vec<BoardShows>>,
    pub shows: Option<BoardShows>,
    pub caption: Option<String>,
    /// The place of the decision in the list of mistakes, and the length of the list.
    pub mistakes: Option<(Option<usize>, usize)>,
    pub players: [SharedString; 2],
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

fn heading_lines(heading: BoardHeading, locale: Locale, p: NeonPalette) -> impl IntoElement {
    let BoardHeading {
        decision,
        place,
        bookmarked,
    } = heading;
    let mark = bookmarked.then(|| I18n::t(locale, "candidate", "markBookmark"));
    let name = [decision.as_str(), &place]
        .into_iter()
        .chain(mark)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    div()
        .id("analysis-board-heading")
        .test_support()
        .aria_label(name.clone())
        .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
        .v_flex()
        .w_full()
        .flex_none()
        // Two lines that never wrap, so the board keeps its place. The tooltip has the rest.
        .child(
            div()
                .text_label()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .truncate()
                .child(decision),
        )
        .child(
            div()
                .text_meta()
                .tabular_nums()
                .text_color(p.muted)
                .truncate()
                .child(if bookmarked {
                    format!("{place} ★")
                } else {
                    place
                }),
        )
}

fn view_label(locale: Locale, view: BoardShows) -> &'static str {
    match view {
        BoardShows::Position => I18n::t(locale, "board-review", "position"),
        BoardShows::Played => I18n::t(locale, "candidate", "played"),
        BoardShows::Best => I18n::t(locale, "candidate", "best"),
    }
}

fn view_choice(
    choices: Vec<BoardShows>,
    shows: Option<BoardShows>,
    locale: Locale,
    on_show: ActionCb<BoardShows>,
) -> impl IntoElement {
    let on_click = on_show.clone();
    ChoiceGroup::new("analysis-board-shows")
        .selected_index(BoardShows::ALL.iter().position(|&view| Some(view) == shows))
        .children(BoardShows::ALL.iter().enumerate().map(|(index, &view)| {
            let label = view_label(locale, view);
            let choice = Choice::new(label).tooltip(format!("{label} ({})", index + 1));
            let Some(place) = choices.iter().position(|&choice| choice == view) else {
                return choice.disabled(true);
            };
            let (choices, on_show) = (choices.clone(), on_show.clone());
            navigable_radio(choice, place, choices.len(), move |target, window, cx| {
                on_show(choices[target], window, cx)
            })
        }))
        .on_change(move |&index, window, cx| on_click(BoardShows::ALL[index], window, cx))
}

fn mistake_steps(
    (shown, total): (Option<usize>, usize),
    locale: Locale,
    p: NeonPalette,
    on_step: ActionCb<bool>,
) -> impl IntoElement {
    let count = match shown {
        Some(index) => I18n::format(
            locale,
            "candidate",
            "indexOfTotal",
            &[
                ("index", Param::from(index as i64 + 1)),
                ("total", Param::from(total as i64)),
            ],
        ),
        None => I18n::format(
            locale,
            "candidate",
            "mistakeCount",
            &[("count", Param::from(total as i64))],
        ),
    };
    let step = |id, icon, tooltip, key, forward| {
        let on_step = on_step.clone();
        ActionButton::new(id)
            .icon(icon)
            .dense_nav()
            .tooltip(tooltip)
            .shortcut(key)
            .palette(p)
            .on_click(move |_, window, cx| on_step(forward, window, cx))
    };
    div()
        .h_flex()
        .flex_none()
        .items_center()
        .gap(px(4.0))
        .child(
            div()
                .id("analysis-mistake-count")
                .test_support()
                .aria_label(count.clone())
                .pr(px(4.0))
                .text_meta()
                .tabular_nums()
                .text_color(p.muted)
                .child(count),
        )
        .child(step(
            "board-prev-mistake",
            ActionIconName::StepBack,
            I18n::t(locale, "board-review", "previousError"),
            "Shift+E",
            false,
        ))
        .child(step(
            "board-next-mistake",
            ActionIconName::StepForward,
            I18n::t(locale, "workspace", "nextError"),
            "E",
            true,
        ))
}

/// A narrower board has the move and the mistakes in a second row below the views.
const ONE_ROW_WIDTH: f32 = 480.0;

/// Renders the center Analysis board column.
pub fn render_board_pane(props: BoardPaneProps<'_>, cx: &App) -> impl IntoElement {
    let locale = current_locale(cx);
    let p = props.palette;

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
        .test_support()
        .children(
            props
                .heading
                .map(|heading| heading_lines(heading, locale, p)),
        );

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

    // As high for one decision as for the next, so the board above never moves.
    let caption = props.caption.map(|caption| {
        div()
            .id("analysis-board-caption")
            .test_support()
            .role(gpui_kit::accesskit::Role::Status)
            .aria_label(caption.clone())
            .text_meta()
            .text_color(p.text)
            .truncate()
            .child(caption)
    });
    let row = || {
        div()
            .h_flex()
            .flex_none()
            .w_full()
            .min_h(px(CONTROL_HEIGHT))
            .items_center()
            .gap(px(12.0))
    };
    let views = props.choices.map(|choices| {
        view_choice(
            choices,
            props.shows,
            locale,
            props.callbacks.on_show.clone(),
        )
    });
    let steps = props
        .mistakes
        .map(|place| mistake_steps(place, locale, p, props.callbacks.on_step_mistake));
    let move_and_steps = |row: Div| {
        row.child(div().flex_1().min_w_0().children(caption))
            .children(steps)
    };
    let controls = div()
        .id("analysis-board-controls")
        .test_support()
        .v_flex()
        .flex_none()
        .w_full()
        .gap(px(4.0));
    root = root.child(if props.width_px < ONE_ROW_WIDTH {
        controls
            .children(views.map(|views| row().child(views)))
            .child(move_and_steps(row()))
    } else {
        controls.child(move_and_steps(row().children(views)))
    });

    if let Some(pos) = props.play
        && let Some(after) = props.preview.final_board(pos)
        && let Ok(before) = <&[i32; 26]>::try_from(pos.board.as_slice())
    {
        let pips = neondojo_rules::backgammon::board::pip_counts;
        let (start, end) = (pips(before), pips(&after));
        let changed = (1..=24)
            .filter(|&i| before[i] != after[i])
            .map(|i| (if pos.player == 0 { i } else { 25 - i }).to_string())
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
    if let Some(pos) = props.play
        && let Some(cand) = props.preview.effective_candidate().map(|c| c.route)
        && let Ok(board_arr) = <&[i32; 26]>::try_from(pos.board.as_slice())
    {
        let d: Vec<u8> = pos
            .dice
            .iter()
            .filter_map(|&v| u8::try_from(v).ok())
            .collect();
        let player_u8 = u8::try_from(pos.player).unwrap_or(0).min(1);
        if d.len() == 2
            && let MovePreview::Unavailable(reason) = project_move(board_arr, player_u8, &d, &cand)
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
