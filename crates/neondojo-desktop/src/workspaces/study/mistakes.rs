//! Study → Recurring Mistakes sub-tab + sticky Right-Hand Group Inspector
//! + interactive `RecurringMistakePractice` modal + unanalyzed matches drawer.

use super::common::{
    ALL_GAME_PLANS, AnalysisLink, CheckerExerciseController, DEFAULT_STUDY_BOARD_WIDTH,
    MAX_STUDY_BOARD_WIDTH, MIN_STUDY_BOARD_WIDTH, MISTAKE_PRACTICE_CONTROLS_WIDTH, UiAction,
    UiCallback, UiCallback2, checker_theme_label, clamp_mistake_practice_board_width_for_viewport,
    cube_eval_to_view_data, cube_offer_radios, cube_response_radios, engine_display_name,
    game_plan_label, independent_only_checkbox, mistake_kind_label,
    mistake_practice_modal_width_px, position_to_board_position, preview_for_notation,
    render_match_context_strip, score_situation_label, study_board_height_px,
};
use super::fsrs_review::{
    ArrowComparisonTarget, StudyBoardResizeProps, render_practice_evaluation_card,
    render_study_board_splitter,
};
use crate::i18n::current_locale;
use crate::keybindings::{
    CTX_STUDY_EXERCISE, CheckOrContinue, CubeDouble, CubeDrop, CubeNoDouble, CubeTake, ShowAnswer,
    SplitterGrow, SplitterGrowFast, SplitterMax, SplitterMin, SplitterReset, SplitterShrink,
    SplitterShrinkFast, UndoCheckerStep,
};
use crate::review::cube_details::CubeDecisionDetailsView;
use crate::review::move_explanation::{MoveExplanationView, explain_checker_plays};
use crate::review::preview_controls::{PreviewBoardControls, move_preview_radios};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, EmptyState, StatusBanner};
use crate::ui::decimal_input::{DecimalInput, DecimalInputConfig, decimal_separator_for_locale};
use crate::ui::filter_chips::{AppliedFilterChip, AppliedFilterChips};
use crate::ui::filter_radios;
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{ModalConfig, ModalSize, open_modal_dialog};
use crate::ui::table::{
    self,
    ColumnWidth::{Fill, Fixed},
};
use gpui_kit::{
    App, AppContext, Entity, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    base::StyledExt,
    component::{WindowExt, tooltip::Tooltip},
    div,
    prelude::FluentBuilder,
    px, uniform_list,
};
use neondojo::checker_themes::CheckerTheme;
use neondojo::databases::Database;
use neondojo::facade::BackendFacade;
use neondojo::game_plan::GamePlan;
use neondojo::model::MatchSummary;
use neondojo::player_insights::ScoreSituation;
use neondojo::practice::evaluation::{
    CubeOfferAction, CubeResponseAction, PracticeAnswer, PracticeVerdict,
};
use neondojo::recurring_mistakes::{
    DecisionHit, MistakeAnswer, MistakeAttempt, MistakeGroup, MistakeKind, MistakePracticeQuestion,
    MistakeReference, MistakeSource, Mistakes, MistakesQuery,
};
use neondojo_board::{BoardView, BoardViewMode};
use neondojo_i18n::{
    I18n, Locale, Param, format_decimal, format_int, format_percent, localize_decision,
    parse_localized_decimal,
};
use std::rc::Rc;
use uuid::Uuid;

/// Viewport width above which the sticky right-hand group inspector docks side-by-side.
const WIDE_INSPECTOR_MIN_WIDTH: f32 = 1120.0;

/// Default equity-loss threshold used for Recurring Mistakes.
pub const DEFAULT_MIN_LOSS: f64 = 0.08;

/// Primary ranking mode for Study → My recurring mistakes (matching `Players → Insights`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum MistakeRankMode {
    #[default]
    Impact,
    Rate,
}

/// Decoded decision hit shown inside the sticky right-hand group inspector.
pub struct InspectorHit {
    pub hit: DecisionHit,
}

impl InspectorHit {
    pub fn from_json(value: &serde_json::Value) -> Option<Self> {
        let obj = value.as_object()?;
        let reference: MistakeReference =
            serde_json::from_value(obj.get("reference")?.clone()).ok()?;
        let kind = obj.get("kind")?.as_str()?.to_string();
        let position: neondojo::model::Position =
            serde_json::from_value(obj.get("position")?.clone()).ok()?;
        let players: [String; 2] = serde_json::from_value(obj.get("players")?.clone()).ok()?;
        let engine = obj.get("engine")?.as_str()?.to_string();
        let plies = obj.get("plies").and_then(|v| v.as_i64()).map(|n| n as i32);
        let depth = obj
            .get("depth")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        let method = obj
            .get("method")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        let source = obj
            .get("source")
            .and_then(|v| v.as_str())
            .and_then(|s| match s {
                "native" => Some(MistakeSource::Native),
                "xg" => Some(MistakeSource::Xg),
                "bgblitz" => Some(MistakeSource::Bgblitz),
                "sgf" => Some(MistakeSource::Sgf),
                _ => None,
            });
        let game_plan: GamePlan = serde_json::from_value(obj.get("game_plan")?.clone()).ok()?;
        let mistake_kind: Option<MistakeKind> = obj
            .get("mistake_kind")
            .and_then(|v| serde_json::from_value(v.clone()).ok());
        let played = obj.get("played")?.as_str()?.to_string();
        let best = obj.get("best")?.as_str()?.to_string();
        let equity_loss = obj.get("equity_loss")?.as_f64()?;
        let match_length = obj.get("match_length")?.as_i64()? as i32;
        let away: Option<[i32; 2]> = obj
            .get("away")
            .and_then(|v| serde_json::from_value(v.clone()).ok());
        let crawford = obj
            .get("crawford")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let cube_value = obj.get("cube_value")?.as_i64()? as i32;
        let cube_owner = obj
            .get("cube_owner")
            .and_then(|v| v.as_i64())
            .map(|n| n as i32);
        let practicable = obj
            .get("practicable")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        Some(Self {
            hit: DecisionHit {
                question: MistakePracticeQuestion {
                    reference,
                    kind,
                    position,
                    players,
                    engine,
                    plies,
                    depth,
                    method,
                    source,
                },
                game_plan,
                mistake_kind,
                played,
                best,
                equity_loss,
                match_length,
                away,
                crawford,
                cube_value,
                cube_owner,
                practicable,
            },
        })
    }
}

/// Interactive state for Study → Recurring Mistakes.
pub struct RecurringMistakesState {
    pub databases: std::rc::Rc<[Database]>,
    pub database_id: Option<Uuid>,
    pub game_plan: Option<GamePlan>,
    pub theme: Option<CheckerTheme>,
    pub score_situation: Option<ScoreSituation>,
    pub rank_mode: MistakeRankMode,
    pub min_loss_input: Entity<DecimalInput>,
    pub min_loss_canonical: String,
    pub data: Option<Mistakes>,
    pub loading: bool,
    pub error: Option<String>,
    pub unanalyzed: Vec<MatchSummary>,
    pub unanalyzed_open: bool,
    pub unanalyzed_loading: bool,
    pub unanalyzed_error: Option<String>,
    // Sticky Right-Hand Group Inspector
    pub selected_group: Option<(GamePlan, MistakeKind)>,
    pub inspector_hits: Vec<InspectorHit>,
    pub inspector_loading: bool,
    pub inspector_error: Option<String>,
    pub inspector_hit_index: usize,
    pub inspector_show_best: bool,
    pub inspector_board_view: Entity<BoardView>,
}

/// Callback invoked when the recurring-mistakes `min_loss` decimal input changes.
pub type MinLossChangeCallback = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

impl RecurringMistakesState {
    pub fn new(
        inspector_board_view: Entity<BoardView>,
        on_min_loss_change: Option<MinLossChangeCallback>,
        initial_min_loss: Option<&str>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let locale = current_locale(cx);
        let sep = decimal_separator_for_locale(locale.code());
        let cfg = DecimalInputConfig::new("mistakes-min-loss", 0.01)
            .min(0.0)
            .max(1000.0)
            .separator(sep)
            .width(96.0);
        let initial = initial_min_loss
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("0.08")
            .to_string();
        let min_loss_input =
            cx.new(|cx| DecimalInput::new(cfg, initial.clone(), on_min_loss_change, window, cx));
        Self {
            databases: Default::default(),
            database_id: None,
            game_plan: None,
            theme: None,
            score_situation: None,
            rank_mode: MistakeRankMode::Impact,
            min_loss_input,
            min_loss_canonical: initial,
            data: None,
            loading: false,
            error: None,
            unanalyzed: Vec::new(),
            unanalyzed_open: false,
            unanalyzed_loading: false,
            unanalyzed_error: None,
            selected_group: None,
            inspector_hits: Vec::new(),
            inspector_loading: false,
            inspector_error: None,
            inspector_hit_index: 0,
            inspector_show_best: true,
            inspector_board_view,
        }
    }

    /// Ends an unanalyzed-matches load; a failure is shown instead of an empty list.
    pub fn finish_unanalyzed(&mut self, result: Result<Vec<MatchSummary>, String>) {
        self.unanalyzed_loading = false;
        match result {
            Ok(items) => {
                self.unanalyzed = items;
                self.unanalyzed_error = None;
            }
            Err(message) => {
                self.unanalyzed.clear();
                self.unanalyzed_error = Some(message);
            }
        }
    }

    pub fn parsed_min_loss(&self, cx: &App) -> Option<f64> {
        let raw = self.min_loss_input.read(cx).canonical_value();
        let val = parse_localized_decimal(Locale::En, raw)?;
        (val.is_finite() && (0.0..=1000.0).contains(&val)).then_some(val)
    }

    pub fn min_loss_differs_from_default(&self, cx: &App) -> Option<f64> {
        let v = self.parsed_min_loss(cx)?;
        ((v - DEFAULT_MIN_LOSS).abs() > 1e-6).then_some(v)
    }

    pub fn build_query(
        &self,
        player: &str,
        independent_only: bool,
        configured_player: Option<String>,
        cx: &App,
    ) -> MistakesQuery {
        MistakesQuery {
            player: (!player.trim().is_empty()).then(|| player.trim().to_string()),
            database_id: self.database_id,
            game_plan: self.game_plan,
            min_loss: self.parsed_min_loss(cx).or(Some(DEFAULT_MIN_LOSS)),
            independent_only: Some(independent_only),
            resolve: configured_player,
            theme: self.theme,
            score_situation: self.score_situation,
        }
    }

    /// Returns groups ordered according to the active ranking mode (`Impact` vs `Rate`).
    pub fn ordered_groups(&self) -> Vec<&MistakeGroup> {
        let Some(data) = &self.data else {
            return Vec::new();
        };
        let mut groups: Vec<&MistakeGroup> = data.groups.iter().collect();
        match self.rank_mode {
            MistakeRankMode::Impact => {
                groups.sort_by(|a, b| b.total_loss.total_cmp(&a.total_loss));
            }
            MistakeRankMode::Rate => {
                let rate_score = |g: &MistakeGroup| match &g.rates {
                    Some(r) if !r.small_sample => r.loss_per_100,
                    _ => -1.0,
                };
                groups.sort_by(|a, b| {
                    rate_score(b)
                        .total_cmp(&rate_score(a))
                        .then_with(|| b.total_loss.total_cmp(&a.total_loss))
                });
            }
        }
        groups
    }

    /// Steps the selected group up or down (`j`/`k`/`↑`/`↓`).
    pub fn step_selected_group(&mut self, delta: isize) -> Option<(GamePlan, MistakeKind)> {
        let ordered = self.ordered_groups();
        if ordered.is_empty() {
            return None;
        }
        let next_idx = match self.selected_group.and_then(|(gp, mk)| {
            ordered
                .iter()
                .position(|g| g.game_plan == gp && g.mistake_kind == mk)
        }) {
            Some(cur) => (cur as isize + delta).clamp(0, (ordered.len() - 1) as isize) as usize,
            None => 0,
        };
        let next = (ordered[next_idx].game_plan, ordered[next_idx].mistake_kind);
        self.selected_group = Some(next);
        Some(next)
    }

    pub fn active_inspector_hit(&self) -> Option<&InspectorHit> {
        self.inspector_hits.get(self.inspector_hit_index)
    }

    pub fn sync_inspector_board(&self, cx: &mut App) {
        let Some(hit) = self.active_inspector_hit() else {
            return;
        };
        let q = &hit.hit.question;
        let bp = position_to_board_position(&q.position);
        let notation = if self.inspector_show_best {
            hit.hit.best.as_str()
        } else {
            hit.hit.played.as_str()
        };
        let preview = if q.kind == "checker" {
            preview_for_notation(&q.position, notation)
        } else {
            None
        };
        let mode = if preview.is_some() {
            BoardViewMode::Arrows
        } else {
            BoardViewMode::Before
        };
        self.inspector_board_view.update(cx, |bv, cx| {
            bv.set_players(q.players[0].clone(), q.players[1].clone(), cx);
            bv.set_cube_offer_pending(q.kind == "cube_response", cx);
            bv.set_show_pip_counts(true, cx);
            bv.set_position(bp, cx);
            bv.set_interaction(None, cx);
            bv.set_preview(preview, mode, cx);
        });
    }
}

pub struct MistakesCallbacks {
    pub on_select_database: UiCallback<Option<Uuid>>,
    pub on_select_game_plan: UiCallback<Option<GamePlan>>,
    pub on_select_theme: UiCallback<Option<CheckerTheme>>,
    pub on_select_score_situation: UiCallback<Option<ScoreSituation>>,
    pub on_reset_min_loss: UiAction,
    pub on_set_rank_mode: UiCallback<MistakeRankMode>,
    pub on_set_independent: UiCallback<bool>,
    pub on_refresh: UiAction,
    pub on_select_group: UiCallback2<GamePlan, MistakeKind>,
    pub on_clear_selected_group: UiAction,
    pub on_practice_group: UiCallback2<GamePlan, MistakeKind>,
    pub on_explore_group: UiCallback2<GamePlan, MistakeKind>,
    pub on_add_group_to_deck: UiCallback2<GamePlan, MistakeKind>,
    pub on_select_inspector_hit: UiCallback<usize>,
    pub on_toggle_inspector_arrow: UiAction,
    pub on_add_references_to_deck: UiCallback<Vec<MistakeReference>>,
    pub on_open_in_analysis: UiCallback<AnalysisLink>,
    pub on_toggle_unanalyzed: UiAction,
    pub on_open_match: UiCallback<Uuid>,
    pub on_open_player: UiCallback<String>,
    pub on_analyze_matches: UiCallback<Vec<Uuid>>,
}

/// Renders Study → Recurring Mistakes (filters, unanalyzed drawer, group table + sticky inspector).
#[allow(clippy::too_many_arguments)]
pub fn render_recurring_mistakes(
    state: &RecurringMistakesState,
    scope_pickers: impl IntoElement,
    selected_player: &str,
    independent_only: bool,
    viewport_width: f32,
    palette: NeonPalette,
    cb: MistakesCallbacks,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let on_plan = cb.on_select_game_plan.clone();
    let plan_row = filter_radios(
        "mistakes-plan-group",
        ALL_GAME_PLANS,
        state.game_plan,
        I18n::t(locale, "recurring-mistakes", "any"),
        |plan| game_plan_label(locale, plan).into(),
        move |&plan, window, cx| on_plan(plan, window, cx),
    );

    let on_theme = cb.on_select_theme.clone();
    let theme_row = div()
        .h_flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .text_micro()
                .text_color(palette.muted)
                .child(format!("{}:", I18n::t(locale, "player-insights", "theme"))),
        )
        .child(compact_filter_chip(
            "mistakes-theme-any",
            I18n::t(locale, "recurring-mistakes", "any"),
            state.theme.is_none(),
            palette,
            {
                let on_theme = on_theme.clone();
                move |window, cx| on_theme(None, window, cx)
            },
        ))
        .children(CheckerTheme::ALL.iter().copied().map(|theme| {
            let active = state.theme == Some(theme);
            let on_theme = on_theme.clone();
            compact_filter_chip(
                SharedString::from(format!("mistakes-theme-{}", theme.label())),
                checker_theme_label(locale, theme),
                active,
                palette,
                move |window, cx| on_theme(Some(theme), window, cx),
            )
        }));

    let on_sit = cb.on_select_score_situation.clone();
    let score_row = div()
        .h_flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(div().text_micro().text_color(palette.muted).child(format!(
            "{}:",
            I18n::t(locale, "player-insights", "scoreSituationsTitle")
        )))
        .child(compact_filter_chip(
            "mistakes-score-any",
            I18n::t(locale, "recurring-mistakes", "any"),
            state.score_situation.is_none(),
            palette,
            {
                let on_sit = on_sit.clone();
                move |window, cx| on_sit(None, window, cx)
            },
        ))
        .children(ScoreSituation::ALL.iter().copied().map(|sit| {
            let active = state.score_situation == Some(sit);
            let on_sit = on_sit.clone();
            compact_filter_chip(
                SharedString::from(format!("mistakes-score-{}", sit.label())),
                score_situation_label(locale, sit),
                active,
                palette,
                move |window, cx| on_sit(Some(sit), window, cx),
            )
        }));

    let on_ref = cb.on_refresh.clone();
    let on_open_player = cb.on_open_player.clone();
    let selected_player_owned = selected_player.trim().to_string();
    let mut chips = Vec::new();
    if let Some(db_id) = state.database_id
        && let Some(db) = state.databases.iter().find(|d| d.id == db_id)
    {
        chips.push(
            AppliedFilterChip::new("db", I18n::t(locale, "recurring-mistakes", "database"))
                .value(db.name.clone()),
        );
    }
    if let Some(gp) = state.game_plan {
        chips.push(
            AppliedFilterChip::new("plan", I18n::t(locale, "game-plan", "title"))
                .value(game_plan_label(locale, gp)),
        );
    }
    if let Some(theme) = state.theme {
        chips.push(
            AppliedFilterChip::new("theme", I18n::t(locale, "player-insights", "theme"))
                .value(checker_theme_label(locale, theme)),
        );
    }
    if let Some(sit) = state.score_situation {
        chips.push(
            AppliedFilterChip::new(
                "score_situation",
                I18n::t(locale, "player-insights", "scoreSituationsTitle"),
            )
            .value(score_situation_label(locale, sit)),
        );
    }
    if let Some(custom_loss) = state.min_loss_differs_from_default(cx) {
        chips.push(
            AppliedFilterChip::new("min_loss", I18n::t(locale, "recurring-mistakes", "minLoss"))
                .value(format_decimal(locale, custom_loss, 2, 3)),
        );
    }
    if independent_only {
        chips.push(AppliedFilterChip::new(
            "independent",
            I18n::t(locale, "recurring-mistakes", "independentOnly"),
        ));
    }

    let on_rm_db = cb.on_select_database.clone();
    let on_rm_gp = cb.on_select_game_plan.clone();
    let on_rm_theme = cb.on_select_theme.clone();
    let on_rm_sit = cb.on_select_score_situation.clone();
    let on_rm_loss = cb.on_reset_min_loss.clone();
    let on_rm_ind = cb.on_set_independent.clone();
    let on_clr_db = cb.on_select_database.clone();
    let on_clr_gp = cb.on_select_game_plan.clone();
    let on_clr_theme = cb.on_select_theme.clone();
    let on_clr_sit = cb.on_select_score_situation.clone();
    let on_clr_loss = cb.on_reset_min_loss.clone();
    let on_clr_ind = cb.on_set_independent.clone();

    let on_rank_impact = cb.on_set_rank_mode.clone();
    let on_rank_rate = cb.on_set_rank_mode.clone();
    let rank_toggle = div()
        .id("mistakes-rank-mode-toggle")
        .test_support()
        .h_flex()
        .items_center()
        .gap(px(4.0))
        .child(compact_filter_chip(
            "mistakes-rank-impact",
            I18n::t(locale, "player-insights", "rankingImpact"),
            state.rank_mode == MistakeRankMode::Impact,
            palette,
            move |window, cx| on_rank_impact(MistakeRankMode::Impact, window, cx),
        ))
        .child(compact_filter_chip(
            "mistakes-rank-rate",
            I18n::t(locale, "player-insights", "rankingAbsolute"),
            state.rank_mode == MistakeRankMode::Rate,
            palette,
            move |window, cx| on_rank_rate(MistakeRankMode::Rate, window, cx),
        ));

    let filters_card = div()
        .id("study-mistakes-filters")
        .test_support()
        .v_flex()
        .gap(px(8.0))
        .p(px(14.0))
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
                        .v_flex()
                        .gap(px(2.0))
                        .child(div().text_panel().text_color(palette.text).child(I18n::t(
                            locale,
                            "recurring-mistakes",
                            "title",
                        )))
                        .child(div().text_meta().text_color(palette.muted).child(I18n::t(
                            locale,
                            "recurring-mistakes",
                            "coverage",
                        ))),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(6.0))
                        .when(!selected_player_owned.is_empty(), |row| {
                            let player_name = selected_player_owned.clone();
                            row.child(
                                ActionButton::new("mistakes-open-player-btn")
                                    .icon(ActionIconName::View)
                                    .label(I18n::t(locale, "player-directory", "openPlayerProfile"))
                                    .palette(palette)
                                    .on_click(move |_, window, cx| {
                                        on_open_player(player_name.clone(), window, cx)
                                    }),
                            )
                        })
                        .child(
                            ActionButton::new("mistakes-refresh-btn")
                                .icon(ActionIconName::Refresh)
                                .label(I18n::t(locale, "recurring-mistakes", "refresh"))
                                .disabled(state.loading)
                                .palette(palette)
                                .on_click(move |_, window, cx| on_ref(window, cx)),
                        ),
                ),
        )
        .child(scope_pickers)
        .child(plan_row)
        .child(theme_row)
        .child(score_row)
        .child(
            div()
                .h_flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(div().text_label().text_color(palette.muted).child(I18n::t(
                                    locale,
                                    "recurring-mistakes",
                                    "minLoss",
                                )))
                                .child(state.min_loss_input.clone()),
                        )
                        .child(independent_only_checkbox(
                            "mistakes-independent-toggle",
                            independent_only,
                            locale,
                            cb.on_set_independent.clone(),
                        )),
                )
                .child(rank_toggle),
        )
        .when(!chips.is_empty(), |this| {
            this.child(
                AppliedFilterChips::new("mistakes-applied-chips", chips)
                    .palette(palette)
                    .on_remove(move |id, window, cx| match id {
                        "db" => on_rm_db(None, window, cx),
                        "plan" => on_rm_gp(None, window, cx),
                        "theme" => on_rm_theme(None, window, cx),
                        "score_situation" => on_rm_sit(None, window, cx),
                        "min_loss" => on_rm_loss(window, cx),
                        "independent" => on_rm_ind(false, window, cx),
                        _ => {}
                    })
                    .on_clear_all(move |window, cx| {
                        on_clr_db(None, window, cx);
                        on_clr_gp(None, window, cx);
                        on_clr_theme(None, window, cx);
                        on_clr_sit(None, window, cx);
                        on_clr_loss(window, cx);
                        if independent_only {
                            on_clr_ind(false, window, cx);
                        }
                    }),
            )
        });

    let mut root = div()
        .id("study-mistakes-panel")
        .test_support()
        .v_flex()
        .gap(px(12.0))
        .w_full()
        .child(filters_card);

    if let Some(err) = &state.error {
        let on_retry = cb.on_refresh.clone();
        root = root.child(
            StatusBanner::new("mistakes-err-banner", BannerKind::Error, err.clone())
                .palette(palette)
                .on_retry(
                    I18n::t(locale, "recurring-mistakes", "retry"),
                    move |_, window, cx| on_retry(window, cx),
                ),
        );
    }

    if state.loading && state.data.is_none() {
        return root.child(
            div()
                .p(px(20.0))
                .text_body()
                .text_color(palette.muted)
                .child(I18n::t(locale, "recurring-mistakes", "loading")),
        );
    }

    if selected_player.trim().is_empty() {
        return root.child(
            EmptyState::new(
                "mistakes-choose-player",
                I18n::t(locale, "recurring-mistakes", "choose"),
                I18n::t(locale, "recurring-mistakes", "chooseHelp"),
            )
            .icon(ActionIconName::Filter)
            .palette(palette),
        );
    }

    let Some(data) = &state.data else {
        return root;
    };

    // Coverage & unanalyzed matches strip
    let on_un = cb.on_toggle_unanalyzed.clone();
    let coverage = format!(
        "{}: {} / {}",
        I18n::t(locale, "recurring-mistakes", "analyzed"),
        format_int(locale, data.analyzed_decisions as i64),
        format_int(locale, data.analyzed_matches as i64)
    );
    root = root.child(
        div()
            .h_flex()
            .items_center()
            .justify_between()
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(8.0))
            .bg(palette.surface_alt)
            .child(
                div()
                    .id("mistakes-player-coverage")
                    .test_support()
                    .role(gpui_kit::Role::Label)
                    .aria_value(coverage.clone())
                    .text_meta()
                    .tabular_nums()
                    .text_color(palette.muted)
                    .child(coverage),
            )
            .when(data.unanalyzed_matches > 0, |this| {
                this.child(
                    crate::ui::panel_toggle(
                        "mistakes-unanalyzed-toggle",
                        I18n::format(
                            locale,
                            "study-overview",
                            "unanalyzed",
                            &[
                                ("missing", Param::from(data.unanalyzed_matches as i64)),
                                ("total", Param::from(data.player_matches as i64)),
                            ],
                        ),
                        Some(ActionIconName::Warning),
                        state.unanalyzed_open,
                    )
                    .on_click(move |_, window, cx| on_un(window, cx)),
                )
            }),
    );

    // Unanalyzed Matches expandable list
    if state.unanalyzed_open {
        let ids: Vec<Uuid> = state.unanalyzed.iter().map(|m| m.id).collect();
        let on_analyze_all = cb.on_analyze_matches.clone();
        let mut un_box = div()
            .id("study-unanalyzed-matches-list")
            .test_support()
            .v_flex()
            .gap(px(6.0))
            .p(px(12.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_panel().text_color(palette.text).child(format!(
                        "{} ({})",
                        I18n::t(locale, "recurring-mistakes", "matches"),
                        state.unanalyzed.len()
                    )))
                    .when(!ids.is_empty(), |this| {
                        this.child(
                            ActionButton::new("mistakes-analyze-all-unanalyzed")
                                .icon(ActionIconName::Analysis)
                                .label(I18n::t(locale, "app", "gameAnalysis.start"))
                                .primary()
                                .palette(palette)
                                .on_click(move |_, window, cx| {
                                    on_analyze_all(ids.clone(), window, cx)
                                }),
                        )
                    }),
            );
        if let Some(err) = &state.unanalyzed_error {
            un_box = un_box.child(
                StatusBanner::new("study-unanalyzed-err", BannerKind::Error, err.clone())
                    .palette(palette),
            );
        }
        for (idx, m) in state.unanalyzed.iter().take(30).enumerate() {
            let mid = m.id;
            let on_open = cb.on_open_match.clone();
            un_box = un_box.child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(6.0))
                    .bg(palette.surface_alt)
                    .child(div().text_table().text_color(palette.text).child(format!(
                        "{} vs {} ({})",
                        m.white,
                        m.black,
                        I18n::match_length(locale, m.match_length)
                    )))
                    .child(
                        ActionButton::new(SharedString::from(format!("unanalyzed-open-{idx}")))
                            .icon(ActionIconName::Open)
                            .label(I18n::t(locale, "workspace", "analysis"))
                            .variant(ActionButtonVariant::Ghost)
                            .palette(palette)
                            .on_click(move |_, window, cx| on_open(mid, window, cx)),
                    ),
            );
        }
        let remaining_unanalyzed = state
            .unanalyzed
            .len()
            .max(data.unanalyzed_matches)
            .saturating_sub(30);
        if remaining_unanalyzed > 0 {
            un_box = un_box.child(
                div()
                    .text_meta()
                    .tabular_nums()
                    .text_color(palette.muted)
                    .child(I18n::format(
                        locale,
                        "study",
                        "andNMore",
                        &[("count", Param::from(remaining_unanalyzed as i64))],
                    )),
            );
        }
        root = root.child(un_box);
    }

    if data.groups.is_empty() {
        return root.child(
            EmptyState::new(
                "mistakes-empty",
                I18n::t(locale, "recurring-mistakes", "title"),
                I18n::t(locale, "recurring-mistakes", "empty"),
            )
            .icon(ActionIconName::Confirm)
            .palette(palette),
        );
    }

    // Mistake Groups Table
    let layout = table::Layout::new("study-mistakes-table", cx);
    let columns = layout.columns([
        (Fill(75.), I18n::t(locale, "game-plan", "title")),
        (Fixed(130.), I18n::t(locale, "recurring-mistakes", "kind")),
        (Fixed(68.), I18n::t(locale, "study", "decisionsShort")),
        (
            Fixed(64.),
            I18n::t(locale, "recurring-mistakes", "occurrences"),
        ),
        (Fixed(58.), I18n::t(locale, "recurring-mistakes", "matches")),
        (
            Fixed(76.),
            I18n::t(locale, "recurring-mistakes", "errorRate"),
        ),
        (
            Fixed(130.),
            I18n::t(locale, "recurring-mistakes", "lossPer100"),
        ),
        (
            Fixed(92.),
            I18n::t(locale, "recurring-mistakes", "totalLoss"),
        ),
        (Fixed(98.), I18n::t(locale, "recurring-mistakes", "trend")),
        (Fixed(148.), I18n::t(locale, "library", "actions")),
    ]);
    let table = table::sized(
        "study-mistakes-table",
        palette,
        columns.map(|(width, _)| width),
        6.,
    )
    .accessibility_label(I18n::t(locale, "recurring-mistakes", "title"))
    .column_count(columns.len())
    .row_count(data.groups.len() + 1)
    .child(
        table::header("mistakes-head", palette).children(columns.iter().enumerate().map(
            |(idx, (width, label))| {
                width.apply(match idx {
                    0 | 1 => layout.heading(idx, label, palette),
                    2..=8 => layout.heading_end(idx, label, palette),
                    _ => layout.head_end(idx, label, palette),
                })
            },
        )),
    );

    struct PreparedMistakeGroup {
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        decisions_txt: String,
        count: usize,
        match_count: usize,
        rate_txt: String,
        loss100_txt: String,
        total_loss_txt: String,
        trend_txt: String,
        small_sample: bool,
    }
    let ordered_base = state.ordered_groups();
    let groups: Vec<PreparedMistakeGroup> = layout
        .sorted(ordered_base, |group, col| {
            use table::SortKey as Key;
            let rates = group.rates.as_ref();
            match col {
                0 => Key::text(game_plan_label(locale, group.game_plan)),
                1 => Key::text(mistake_kind_label(locale, group.mistake_kind)),
                2 => Key::optional(rates.map(|r| r.decision_count as f64)),
                3 => Key::number(group.count as f64),
                4 => Key::number(group.match_count as f64),
                5 => Key::optional(rates.map(|rates| rates.error_rate)),
                6 => Key::optional(
                    rates
                        .filter(|rates| !rates.small_sample)
                        .map(|rates| rates.loss_per_100),
                ),
                7 => Key::number(group.total_loss),
                8 => Key::optional(
                    rates
                        .and_then(|rates| rates.trend.as_ref())
                        .map(|trend| trend.recent_error_rate - trend.earlier_error_rate),
                ),
                _ => Key::Missing,
            }
        })
        .into_iter()
        .map(|group| {
            let small_sample = group.rates.as_ref().is_some_and(|r| r.small_sample);
            let decisions_txt = group
                .rates
                .as_ref()
                .map(|r| format_int(locale, r.decision_count as i64))
                .unwrap_or_else(|| "—".into());
            let (rate_txt, loss100_txt, trend_txt) = match &group.rates {
                Some(r) => (
                    format_percent(locale, r.error_rate, 1),
                    if r.small_sample {
                        I18n::t(locale, "recurring-mistakes", "smallSample").to_string()
                    } else {
                        format_decimal(locale, r.loss_per_100, 2, 2)
                    },
                    r.trend
                        .as_ref()
                        .map(|t| {
                            format!(
                                "{} → {}",
                                format_percent(locale, t.earlier_error_rate, 0),
                                format_percent(locale, t.recent_error_rate, 0)
                            )
                        })
                        .unwrap_or_else(|| "—".into()),
                ),
                None => ("—".into(), "—".into(), "—".into()),
            };
            PreparedMistakeGroup {
                game_plan: group.game_plan,
                mistake_kind: group.mistake_kind,
                decisions_txt,
                count: group.count,
                match_count: group.match_count,
                rate_txt,
                loss100_txt,
                total_loss_txt: format_decimal(locale, group.total_loss, 3, 3),
                trend_txt,
                small_sample,
            }
        })
        .collect();
    let group_count = groups.len();
    let groups = std::sync::Arc::new(groups);
    let selected_group = state.selected_group;
    let on_select_group = cb.on_select_group.clone();
    let on_practice_group = cb.on_practice_group.clone();
    let on_explore_group = cb.on_explore_group.clone();
    let on_add_group = cb.on_add_group_to_deck.clone();
    let list_height = px((group_count as f32 * 40.0).clamp(120.0, 520.0));
    let rows_list = uniform_list(
        "mistakes-groups-list",
        group_count,
        move |range, _window, _cx| {
            let cell = table::cells(&columns);
            let mut out = Vec::with_capacity(range.len());
            for idx in range {
                let Some(group) = groups.get(idx) else {
                    continue;
                };
                let gp = group.game_plan;
                let mk = group.mistake_kind;
                let active = selected_group == Some((gp, mk));
                let on_sel = on_select_group.clone();
                let on_practice = on_practice_group.clone();
                let on_explore = on_explore_group.clone();
                let on_add = on_add_group.clone();
                let hover_bg = palette.surface_alt;
                let row_text_color = if group.small_sample {
                    palette.muted
                } else {
                    palette.text
                };

                out.push(
                    table::activatable(
                        table::row(
                            SharedString::from(format!("mistakes-group-row-{idx}")),
                            idx + 2,
                            palette,
                        ),
                        palette,
                    )
                    .aria_selected(active)
                    .bg(if active {
                        palette.selected
                    } else {
                        palette.surface
                    })
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .when(group.small_sample, |r| {
                        let tip = I18n::t(locale, "player-insights", "smallSampleHint").to_string();
                        r.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                    })
                    .on_click(move |_, window, cx| on_sel(gp, mk, window, cx))
                    .tabular_nums()
                    .text_color(row_text_color)
                    .child(
                        cell(1)
                            .font_weight(FontWeight::MEDIUM)
                            .child(game_plan_label(locale, gp)),
                    )
                    .child(cell(2).child(mistake_kind_label(locale, mk)))
                    .child(
                        cell(3)
                            .text_right()
                            .text_color(palette.muted)
                            .child(group.decisions_txt.clone()),
                    )
                    .child(
                        cell(4)
                            .text_right()
                            .child(format_int(locale, group.count as i64)),
                    )
                    .child(
                        cell(5)
                            .text_right()
                            .child(format_int(locale, group.match_count as i64)),
                    )
                    .child(cell(6).text_right().child(group.rate_txt.clone()))
                    .child(cell(7).text_right().child(group.loss100_txt.clone()))
                    .child(
                        cell(8)
                            .text_right()
                            .font_weight(FontWeight::MEDIUM)
                            .child(group.total_loss_txt.clone()),
                    )
                    .child(
                        cell(9)
                            .text_right()
                            .text_color(palette.muted)
                            .child(group.trend_txt.clone()),
                    )
                    .child(
                        cell(10)
                            .h_flex()
                            .items_center()
                            .justify_end()
                            .gap(px(4.0))
                            .child(
                                ActionButton::new(SharedString::from(format!(
                                    "mistakes-practice-{idx}"
                                )))
                                .icon(ActionIconName::Play)
                                .label(I18n::t(locale, "recurring-mistakes", "practice"))
                                .palette(palette)
                                .on_click(
                                    move |_, window, cx| {
                                        cx.stop_propagation();
                                        on_practice(gp, mk, window, cx);
                                    },
                                ),
                            )
                            .child(
                                ActionButton::new(SharedString::from(format!(
                                    "mistakes-add-deck-{idx}"
                                )))
                                .icon(ActionIconName::Deck)
                                .tooltip(I18n::t(locale, "player-insights", "addToDeck"))
                                .variant(ActionButtonVariant::Ghost)
                                .dense_nav()
                                .palette(palette)
                                .on_click(
                                    move |_, window, cx| {
                                        cx.stop_propagation();
                                        on_add(gp, mk, window, cx);
                                    },
                                ),
                            )
                            .child(
                                ActionButton::new(SharedString::from(format!(
                                    "mistakes-explore-{idx}"
                                )))
                                .icon(ActionIconName::Open)
                                .tooltip(I18n::t(locale, "player-insights", "exploreInPositions"))
                                .variant(ActionButtonVariant::Ghost)
                                .dense_nav()
                                .palette(palette)
                                .on_click(
                                    move |_, window, cx| {
                                        cx.stop_propagation();
                                        on_explore(gp, mk, window, cx);
                                    },
                                ),
                            ),
                    ),
                );
            }
            out
        },
    )
    .w_full()
    .h(list_height);

    let table_scroll = div().flex_1().min_w(px(0.0)).child(table::scroll(
        "study-mistakes-scroll",
        table.child(rows_list),
    ));

    let inspector = state
        .selected_group
        .map(|(gp, mk)| render_group_inspector(state, gp, mk, palette, &cb, locale));

    let split_side_by_side = viewport_width <= 0.0 || viewport_width >= WIDE_INSPECTOR_MIN_WIDTH;
    let body_section = if split_side_by_side {
        div()
            .h_flex()
            .items_start()
            .gap(px(14.0))
            .w_full()
            .child(table_scroll)
            .when_some(inspector, |this, panel| this.child(panel))
    } else {
        div()
            .v_flex()
            .gap(px(14.0))
            .w_full()
            .child(table_scroll)
            .when_some(inspector, |this, panel| this.child(panel))
    };

    root.child(body_section)
}

fn compact_filter_chip(
    id: impl Into<SharedString>,
    label: &str,
    active: bool,
    palette: NeonPalette,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    gpui_kit::base::Button::new(id.into())
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(4.0))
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
        .text_micro()
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            palette.accent
        } else {
            palette.muted
        })
        .cursor_pointer()
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(label.to_string())
}

fn render_group_inspector(
    state: &RecurringMistakesState,
    gp: GamePlan,
    mk: MistakeKind,
    palette: NeonPalette,
    cb: &MistakesCallbacks,
    locale: Locale,
) -> impl IntoElement {
    let on_close = cb.on_clear_selected_group.clone();
    let on_practice = cb.on_practice_group.clone();
    let on_explore = cb.on_explore_group.clone();
    let on_add_group = cb.on_add_group_to_deck.clone();
    let on_toggle_arrow = cb.on_toggle_inspector_arrow.clone();
    let on_add_refs = cb.on_add_references_to_deck.clone();
    let on_open_analysis = cb.on_open_in_analysis.clone();

    let title = format!(
        "{} · {}",
        game_plan_label(locale, gp),
        mistake_kind_label(locale, mk)
    );
    let mut panel = div()
        .id("study-mistakes-inspector")
        .test_support()
        .v_flex()
        .gap(px(10.0))
        .w(px(360.0))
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
                .gap(px(6.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_panel()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette.text)
                        .child(title),
                )
                .child(
                    ActionButton::new("mistakes-inspector-close")
                        .icon(ActionIconName::Close)
                        .variant(ActionButtonVariant::Ghost)
                        .dense_nav()
                        .palette(palette)
                        .on_click(move |_, window, cx| on_close(window, cx)),
                ),
        )
        .child(
            div()
                .h_flex()
                .flex_wrap()
                .gap(px(6.0))
                .child(
                    ActionButton::new("mistakes-inspector-practice")
                        .icon(ActionIconName::Play)
                        .label(I18n::t(locale, "recurring-mistakes", "practice"))
                        .primary()
                        .palette(palette)
                        .on_click(move |_, window, cx| on_practice(gp, mk, window, cx)),
                )
                .child(
                    ActionButton::new("mistakes-inspector-add-group-deck")
                        .icon(ActionIconName::Deck)
                        .label(I18n::t(locale, "player-insights", "addToDeck"))
                        .palette(palette)
                        .on_click(move |_, window, cx| on_add_group(gp, mk, window, cx)),
                )
                .child(
                    ActionButton::new("mistakes-inspector-explore")
                        .icon(ActionIconName::Open)
                        .label(I18n::t(locale, "player-insights", "exploreInPositions"))
                        .variant(ActionButtonVariant::Ghost)
                        .palette(palette)
                        .on_click(move |_, window, cx| on_explore(gp, mk, window, cx)),
                ),
        );

    if let Some(err) = &state.inspector_error {
        panel = panel.child(
            StatusBanner::new("mistakes-inspector-err", BannerKind::Error, err.clone())
                .palette(palette),
        );
    }
    if state.inspector_loading && state.inspector_hits.is_empty() {
        return panel.child(div().text_meta().text_color(palette.muted).child(I18n::t(
            locale,
            "study",
            "loadingPosition",
        )));
    }

    if let Some(active) = state.active_inspector_hit() {
        let q = &active.hit.question;
        let board_h = study_board_height_px(336.0);
        if let Some(ctx_strip) = render_match_context_strip(
            "mistakes-inspector-match-context",
            &q.position,
            &q.players,
            &q.kind,
            None,
            Some(active.hit.game_plan),
            locale,
            palette,
        ) {
            panel = panel.child(ctx_strip);
        }
        let active_ref = q.reference.clone();
        let link = AnalysisLink::from_mistake(q);
        panel = panel
            .child(
                div()
                    .id("mistakes-inspector-board-frame")
                    .test_support()
                    .h(px(board_h))
                    .w_full()
                    .rounded(px(8.0))
                    .overflow_hidden()
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface_alt)
                    .child(state.inspector_board_view.clone()),
            )
            .child(
                div()
                    .v_flex()
                    .gap(px(4.0))
                    .p(px(8.0))
                    .rounded(px(6.0))
                    .bg(palette.surface_alt)
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .text_meta()
                            .tabular_nums()
                            .child(div().text_color(palette.text).child(format!(
                                "{} → {}",
                                localize_decision(locale, &active.hit.played),
                                localize_decision(locale, &active.hit.best)
                            )))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(palette.danger_text)
                                    .child(format!(
                                        "−{}",
                                        format_decimal(locale, active.hit.equity_loss, 3, 3)
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .when(q.kind == "checker", |row| {
                                row.child(
                                    ActionButton::new("mistakes-inspector-toggle-arrow")
                                        .label(I18n::t(
                                            locale,
                                            "player-insights",
                                            if state.inspector_show_best {
                                                "showingBest"
                                            } else {
                                                "showingPlayed"
                                            },
                                        ))
                                        .variant(ActionButtonVariant::Ghost)
                                        .palette(palette)
                                        .on_click(move |_, window, cx| on_toggle_arrow(window, cx)),
                                )
                            })
                            .child(
                                ActionButton::new("mistakes-inspector-add-hit")
                                    .icon(ActionIconName::Deck)
                                    .label(I18n::t(locale, "player-insights", "addToDeck"))
                                    .variant(ActionButtonVariant::Ghost)
                                    .palette(palette)
                                    .on_click(move |_, window, cx| {
                                        on_add_refs(vec![active_ref.clone()], window, cx)
                                    }),
                            )
                            .when(!link.match_id.is_nil(), |row| {
                                row.child(
                                    ActionButton::new("mistakes-inspector-open-match")
                                        .icon(ActionIconName::Open)
                                        .label(I18n::t(locale, "player-insights", "openMatch"))
                                        .variant(ActionButtonVariant::Ghost)
                                        .palette(palette)
                                        .on_click(move |_, window, cx| {
                                            on_open_analysis(link, window, cx)
                                        }),
                                )
                            }),
                    ),
            );
    }

    if !state.inspector_hits.is_empty() {
        let mut hit_list = div()
            .id("mistakes-inspector-hit-list")
            .test_support()
            .v_flex()
            .gap(px(3.0))
            .max_h(px(260.0))
            .overflow_y_scroll();
        for (idx, item) in state.inspector_hits.iter().take(20).enumerate() {
            let active = idx == state.inspector_hit_index;
            let on_sel_hit = cb.on_select_inspector_hit.clone();
            let hover_bg = palette.surface_alt;
            let q = &item.hit.question;
            let score_txt = if item.hit.match_length == 0 {
                I18n::t(locale, "player-insights", "scoreMoney").to_string()
            } else if let Some([a, b]) = item.hit.away {
                format!("{a}a/{b}a")
            } else {
                I18n::match_length(locale, item.hit.match_length)
            };
            let action_txt = if q.kind == "checker" && q.position.dice.len() == 2 {
                format!("{}-{}", q.position.dice[0], q.position.dice[1])
            } else {
                localize_decision(locale, &item.hit.played)
            };
            hit_list = hit_list.child(
                div()
                    .id(SharedString::from(format!("mistakes-inspector-hit-{idx}")))
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .px(px(7.0))
                    .py(px(4.0))
                    .rounded(px(5.0))
                    .cursor_pointer()
                    .bg(if active {
                        palette.selected
                    } else {
                        palette.surface
                    })
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(move |_, window, cx| on_sel_hit(idx, window, cx))
                    .text_micro()
                    .tabular_nums()
                    .child(
                        div()
                            .text_color(palette.muted)
                            .child(format!("#{}", idx + 1)),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.danger_text)
                            .child(format!(
                                "−{}",
                                format_decimal(locale, item.hit.equity_loss, 3, 3)
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_color(palette.text)
                            .child(format!(
                                "G{}.{} · {action_txt}",
                                q.reference.game_no, q.reference.decision_no
                            )),
                    )
                    .child(div().text_color(palette.muted).child(score_txt)),
            );
        }
        panel = panel.child(hit_list);
    } else if !state.inspector_loading {
        panel = panel.child(div().text_meta().text_color(palette.muted).child(I18n::t(
            locale,
            "player-insights",
            "noErrors",
        )));
    }

    panel
}

// ── Interactive `RecurringMistakePractice` Modal ─────────────────────────────

/// Recorded result of one completed question inside a Mistake Practice session.
#[derive(Debug, Clone)]
pub struct MistakePracticeOutcome {
    pub reference: MistakeReference,
    pub verdict: Option<PracticeVerdict>,
    pub practice_loss: Option<f64>,
    pub original_loss: f64,
    pub revealed_only: bool,
}

impl MistakePracticeOutcome {
    pub fn is_missed(&self) -> bool {
        self.revealed_only || matches!(self.verdict, Some(PracticeVerdict::Error))
    }
}

pub struct MistakePracticeModalState {
    pub title: String,
    pub items: Vec<MistakePracticeQuestion>,
    pub index: usize,
    pub loading: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub checker: Option<CheckerExerciseController>,
    pub selected_cube_offer: Option<CubeOfferAction>,
    pub selected_cube_response: Option<CubeResponseAction>,
    pub attempt: Option<MistakeAttempt>,
    pub revealed: Option<MistakeAnswer>,
    pub arrow_target: ArrowComparisonTarget,
    pub preview_mode: BoardViewMode,
    pub outcomes: Vec<MistakePracticeOutcome>,
    pub board_view: Entity<BoardView>,
    pub board_width: u32,
    pub modal_focus: FocusHandle,
    pub splitter_focus: FocusHandle,
    pub dragging_splitter: bool,
    pub drag_start_x: f32,
    pub drag_start_width: u32,
}

impl MistakePracticeModalState {
    pub fn effective_board_width(&self, window: &Window) -> u32 {
        let vp = window.viewport_size();
        clamp_mistake_practice_board_width_for_viewport(
            self.board_width,
            f32::from(vp.width),
            f32::from(vp.height),
        )
    }

    pub fn modal_width_px(&self, window: &Window) -> f32 {
        mistake_practice_modal_width_px(self.effective_board_width(window))
    }

    pub fn adjust_board_width(&mut self, delta: i32, window: &Window) -> u32 {
        let vp = window.viewport_size();
        let base = clamp_mistake_practice_board_width_for_viewport(
            self.board_width,
            f32::from(vp.width),
            f32::from(vp.height),
        );
        let target = (base as i32 + delta).max(MIN_STUDY_BOARD_WIDTH as i32) as u32;
        let next = clamp_mistake_practice_board_width_for_viewport(
            target,
            f32::from(vp.width),
            f32::from(vp.height),
        );
        self.board_width = next;
        next
    }

    pub fn set_board_width(&mut self, width: u32, window: &Window) -> u32 {
        let vp = window.viewport_size();
        let next = clamp_mistake_practice_board_width_for_viewport(
            width,
            f32::from(vp.width),
            f32::from(vp.height),
        );
        self.board_width = next;
        next
    }

    pub fn current(&self) -> Option<&MistakePracticeQuestion> {
        self.items.get(self.index)
    }

    /// Records the current question's result once before advancing to the next question.
    pub fn record_current_outcome(&mut self) {
        let Some(q) = self.current() else {
            return;
        };
        if self.outcomes.iter().any(|o| o.reference == q.reference) {
            return;
        }
        if let Some(att) = &self.attempt {
            self.outcomes.push(MistakePracticeOutcome {
                reference: q.reference.clone(),
                verdict: Some(att.evaluation.verdict),
                practice_loss: Some(att.evaluation.equity_loss),
                original_loss: att.original.equity_loss,
                revealed_only: false,
            });
        } else if let Some(rev) = &self.revealed {
            self.outcomes.push(MistakePracticeOutcome {
                reference: q.reference.clone(),
                verdict: None,
                practice_loss: None,
                original_loss: rev.equity_loss,
                revealed_only: true,
            });
        }
    }

    pub fn missed_references(&self) -> Vec<MistakeReference> {
        self.outcomes
            .iter()
            .filter(|o| o.is_missed())
            .map(|o| o.reference.clone())
            .collect()
    }

    pub fn load_current_question(&mut self, facade: Option<&BackendFacade>, cx: &mut App) {
        self.attempt = None;
        self.revealed = None;
        self.selected_cube_offer = None;
        self.selected_cube_response = None;
        self.arrow_target = ArrowComparisonTarget::BestPlay;
        self.preview_mode = BoardViewMode::Arrows;
        self.error = None;
        if let Some(q) = self.items.get(self.index) {
            self.checker = (q.kind == "checker")
                .then(|| CheckerExerciseController::from_position(&q.position, facade));
        } else {
            self.checker = None;
        }
        self.sync_board(cx);
    }

    pub fn build_pending_answer(&self) -> Option<PracticeAnswer> {
        let q = self.current()?;
        match q.kind.as_str() {
            "checker" => {
                self.checker
                    .as_ref()
                    .filter(|c| c.is_complete())
                    .map(|c| PracticeAnswer::Checker {
                        steps: c.play_steps(),
                    })
            }
            "cube_offer" => self
                .selected_cube_offer
                .map(|action| PracticeAnswer::CubeOffer { action }),
            "cube_response" => self
                .selected_cube_response
                .map(|action| PracticeAnswer::CubeResponse { action }),
            _ => None,
        }
    }

    pub fn sync_board(&self, cx: &mut App) {
        let Some(q) = self.current() else {
            return;
        };
        let mut bp = position_to_board_position(&q.position);
        let answered = self.attempt.is_some() || self.revealed.is_some();
        let interaction = if !answered && q.kind == "checker" {
            if let Some(ctrl) = &self.checker {
                bp.board = ctrl.current_board();
                bp.dice = ctrl.displayed_dice();
                Some(ctrl.interaction_state())
            } else {
                None
            }
        } else {
            None
        };
        let preview = if answered && q.kind == "checker" {
            let notation = match self.arrow_target {
                ArrowComparisonTarget::BestPlay => self
                    .attempt
                    .as_ref()
                    .map(|a| a.evaluation.best.as_str())
                    .or_else(|| self.revealed.as_ref().map(|r| r.best.as_str())),
                ArrowComparisonTarget::YourMove => self
                    .attempt
                    .as_ref()
                    .map(|a| a.evaluation.chosen.as_str())
                    .filter(|s| !s.is_empty())
                    .or_else(|| self.revealed.as_ref().map(|r| r.played.as_str())),
            };
            notation.and_then(|n| preview_for_notation(&q.position, n))
        } else {
            None
        };
        let mode = if preview.is_some() {
            self.preview_mode
        } else {
            BoardViewMode::Before
        };
        self.board_view.update(cx, |bv, cx| {
            bv.set_players(q.players[0].clone(), q.players[1].clone(), cx);
            bv.set_cube_offer_pending(q.kind == "cube_response", cx);
            bv.set_show_pip_counts(true, cx);
            bv.set_position(bp, cx);
            bv.set_interaction(interaction, cx);
            bv.set_preview(preview, mode, cx);
        });
    }
}

fn source_label(locale: Locale, source: Option<MistakeSource>) -> &'static str {
    let key = match source {
        Some(MistakeSource::Xg) => "xgSource",
        Some(MistakeSource::Bgblitz) => "bgblitzSource",
        Some(MistakeSource::Sgf) => "sgfSource",
        _ => "nativeSource",
    };
    I18n::t(locale, "recurring-mistakes", key)
}

pub struct MistakePracticeCallbacks {
    pub on_check: UiCallback<Entity<MistakePracticeModalState>>,
    pub on_reveal: UiCallback<Entity<MistakePracticeModalState>>,
    pub on_next: UiCallback<Entity<MistakePracticeModalState>>,
    pub on_add_references_to_deck: UiCallback<Vec<MistakeReference>>,
    pub on_open_in_analysis: UiCallback<AnalysisLink>,
    pub on_board_width_commit: UiCallback<u32>,
    pub on_close: Option<crate::ui::modal::ModalCloseCallback>,
}

pub fn open_mistake_practice_modal(
    state: Entity<MistakePracticeModalState>,
    cb: MistakePracticeCallbacks,
    window: &mut Window,
    cx: &mut App,
) {
    let MistakePracticeCallbacks {
        on_check,
        on_reveal,
        on_next,
        on_add_references_to_deck,
        on_open_in_analysis,
        on_board_width_commit,
        on_close,
    } = cb;
    let locale = current_locale(cx);
    let title = state.read(cx).title.clone();
    let modal_focus_init = state.read(cx).modal_focus.clone();
    let st_width = state.clone();
    let st_cancel = state.clone();
    let st_body = state.clone();
    let st_footer = state;
    let config = ModalConfig::new(I18n::t(locale, "recurring-mistakes", "practiceTitle"))
        .subtitle(title)
        .size(ModalSize::ExtraWide)
        .dynamic_width(move |window, cx| st_width.read(cx).modal_width_px(window))
        .on_request_close(std::rc::Rc::new(move |_, window, cx| {
            let canceled_drag = st_cancel.update(cx, |s, cx| {
                if s.dragging_splitter {
                    s.dragging_splitter = false;
                    s.board_width = s.drag_start_width;
                    cx.notify();
                    true
                } else {
                    false
                }
            });
            if !canceled_drag {
                window.close_dialog(cx);
            }
        }));

    let on_next_footer = on_next.clone();
    open_modal_dialog(
        window,
        cx,
        config,
        move |window, cx| {
            let p = NeonTheme::current_palette(cx);
            let locale = current_locale(cx);
            let st = st_body.read(cx);
            let vp = window.viewport_size();
            let board_width = st.effective_board_width(window);
            let board_h = study_board_height_px(board_width as f32);
            let dragging_splitter = st.dragging_splitter;
            let modal_focus = st.modal_focus.clone();
            let splitter_focus = st.splitter_focus.clone();

            let reset_width: UiAction = std::rc::Rc::new({
                let st = st_body.clone();
                let commit = on_board_width_commit.clone();
                move |window, cx| {
                    let next = st.update(cx, |s, cx| {
                        s.dragging_splitter = false;
                        let width = s.set_board_width(DEFAULT_STUDY_BOARD_WIDTH, window);
                        cx.notify();
                        width
                    });
                    commit(next, window, cx);
                }
            });
            let mut body = div()
                .id("recurring-mistake-practice-modal")
                .test_support()
                .key_context(CTX_STUDY_EXERCISE)
                .track_focus(&modal_focus)
                .on_action({
                    let reset = reset_width.clone();
                    move |_: &crate::keybindings::ResetPaneWidths, window, cx| reset(window, cx)
                })
                // Full exercise keyboard shortcuts inside the modal
                .on_action({
                    let st = st_body.clone();
                    let cb_check = on_check.clone();
                    let cb_reveal = on_reveal.clone();
                    let cb_next = on_next.clone();
                    move |_: &CheckOrContinue, window, cx| {
                        let (answered, can_check, busy, has_current) = {
                            let s = st.read(cx);
                            (
                                s.attempt.is_some() || s.revealed.is_some(),
                                s.build_pending_answer().is_some(),
                                s.busy,
                                s.current().is_some(),
                            )
                        };
                        if !has_current || busy {
                            return;
                        }
                        if answered {
                            cb_next(st.clone(), window, cx);
                        } else if can_check {
                            cb_check(st.clone(), window, cx);
                        } else {
                            cb_reveal(st.clone(), window, cx);
                        }
                    }
                })
                .on_action({
                    let st = st_body.clone();
                    let cb_reveal = on_reveal.clone();
                    move |_: &ShowAnswer, window, cx| {
                        let can_reveal = {
                            let s = st.read(cx);
                            s.current().is_some()
                                && !s.busy
                                && s.attempt.is_none()
                                && s.revealed.is_none()
                        };
                        if can_reveal {
                            cb_reveal(st.clone(), window, cx);
                        }
                    }
                })
                .on_action({
                    let st = st_body.clone();
                    move |_: &UndoCheckerStep, _, cx| {
                        st.update(cx, |s, cx| {
                            if s.attempt.is_some() || s.revealed.is_some() || s.busy {
                                return;
                            }
                            if let Some(c) = s.checker.as_mut()
                                && c.undo_step()
                            {
                                s.sync_board(cx);
                                cx.notify();
                            }
                        });
                    }
                })
                .on_action({
                    let st = st_body.clone();
                    move |_: &CubeNoDouble, _, cx| {
                        st.update(cx, |s, cx| {
                            if s.attempt.is_none()
                                && s.revealed.is_none()
                                && s.current().is_some_and(|q| q.kind == "cube_offer")
                            {
                                s.selected_cube_offer = Some(CubeOfferAction::NoDouble);
                                cx.notify();
                            }
                        });
                    }
                })
                .on_action({
                    let st = st_body.clone();
                    move |_: &CubeDouble, _, cx| {
                        st.update(cx, |s, cx| {
                            if s.attempt.is_none()
                                && s.revealed.is_none()
                                && s.current().is_some_and(|q| q.kind == "cube_offer")
                            {
                                s.selected_cube_offer = Some(CubeOfferAction::Double);
                                cx.notify();
                            }
                        });
                    }
                })
                .on_action({
                    let st = st_body.clone();
                    move |_: &CubeTake, _, cx| {
                        st.update(cx, |s, cx| {
                            if s.attempt.is_none()
                                && s.revealed.is_none()
                                && s.current().is_some_and(|q| q.kind == "cube_response")
                            {
                                s.selected_cube_response = Some(CubeResponseAction::Take);
                                cx.notify();
                            }
                        });
                    }
                })
                .on_action({
                    let st = st_body.clone();
                    move |_: &CubeDrop, _, cx| {
                        st.update(cx, |s, cx| {
                            if s.attempt.is_none()
                                && s.revealed.is_none()
                                && s.current().is_some_and(|q| q.kind == "cube_response")
                            {
                                s.selected_cube_response = Some(CubeResponseAction::Drop);
                                cx.notify();
                            }
                        });
                    }
                })
                .on_key_down({
                    let st = st_body.clone();
                    move |ev: &KeyDownEvent, _, cx| {
                        if ev.keystroke.key.as_str() == "space"
                            && !ev.keystroke.modifiers.modified()
                        {
                            st.update(cx, |s, cx| {
                                if s.current().is_none_or(|q| q.kind != "checker") {
                                    return;
                                }
                                if s.attempt.is_some() || s.revealed.is_some() {
                                    s.arrow_target = match s.arrow_target {
                                        ArrowComparisonTarget::BestPlay => {
                                            ArrowComparisonTarget::YourMove
                                        }
                                        ArrowComparisonTarget::YourMove => {
                                            ArrowComparisonTarget::BestPlay
                                        }
                                    };
                                } else if !s.checker.as_mut().is_some_and(|c| c.swap_dice()) {
                                    return;
                                }
                                s.sync_board(cx);
                                cx.notify();
                            });
                        }
                    }
                })
                .on_action({
                    let st = st_body.clone();
                    let commit = on_board_width_commit.clone();
                    move |_: &SplitterShrink, window, cx| {
                        let next = st.update(cx, |s, cx| {
                            let w = s.adjust_board_width(-24, window);
                            cx.notify();
                            w
                        });
                        commit(next, window, cx);
                    }
                })
                .on_action({
                    let st = st_body.clone();
                    let commit = on_board_width_commit.clone();
                    move |_: &SplitterGrow, window, cx| {
                        let next = st.update(cx, |s, cx| {
                            let w = s.adjust_board_width(24, window);
                            cx.notify();
                            w
                        });
                        commit(next, window, cx);
                    }
                })
                .on_action({
                    let st = st_body.clone();
                    let commit = on_board_width_commit.clone();
                    move |_: &SplitterShrinkFast, window, cx| {
                        let next = st.update(cx, |s, cx| {
                            let w = s.adjust_board_width(-80, window);
                            cx.notify();
                            w
                        });
                        commit(next, window, cx);
                    }
                })
                .on_action({
                    let st = st_body.clone();
                    let commit = on_board_width_commit.clone();
                    move |_: &SplitterGrowFast, window, cx| {
                        let next = st.update(cx, |s, cx| {
                            let w = s.adjust_board_width(80, window);
                            cx.notify();
                            w
                        });
                        commit(next, window, cx);
                    }
                })
                .on_action({
                    let st = st_body.clone();
                    let commit = on_board_width_commit.clone();
                    move |_: &SplitterMin, window, cx| {
                        let next = st.update(cx, |s, cx| {
                            let w = s.set_board_width(MIN_STUDY_BOARD_WIDTH, window);
                            cx.notify();
                            w
                        });
                        commit(next, window, cx);
                    }
                })
                .on_action({
                    let st = st_body.clone();
                    let commit = on_board_width_commit.clone();
                    move |_: &SplitterMax, window, cx| {
                        let next = st.update(cx, |s, cx| {
                            let w = s.set_board_width(MAX_STUDY_BOARD_WIDTH, window);
                            cx.notify();
                            w
                        });
                        commit(next, window, cx);
                    }
                })
                .on_action({
                    let st = st_body.clone();
                    let commit = on_board_width_commit.clone();
                    move |_: &SplitterReset, window, cx| {
                        let next = st.update(cx, |s, cx| {
                            let w = s.set_board_width(DEFAULT_STUDY_BOARD_WIDTH, window);
                            cx.notify();
                            w
                        });
                        commit(next, window, cx);
                    }
                })
                .on_mouse_move({
                    let st = st_body.clone();
                    move |ev: &MouseMoveEvent, window, cx| {
                        st.update(cx, |s, cx| {
                            if !s.dragging_splitter {
                                return;
                            }
                            let dx = f32::from(ev.position.x) - s.drag_start_x;
                            let target =
                                (s.drag_start_width as f32 + dx * 2.0).round().max(0.0) as u32;
                            s.set_board_width(target, window);
                            cx.notify();
                        });
                    }
                })
                .on_mouse_up(MouseButton::Left, {
                    let st = st_body.clone();
                    let commit = on_board_width_commit.clone();
                    move |_: &MouseUpEvent, window, cx| {
                        let committed = st.update(cx, |s, cx| {
                            if !s.dragging_splitter {
                                return None;
                            }
                            s.dragging_splitter = false;
                            let width = s.board_width;
                            cx.notify();
                            Some(width)
                        });
                        if let Some(width) = committed {
                            commit(width, window, cx);
                        }
                    }
                })
                .on_mouse_up_out(MouseButton::Left, {
                    let st = st_body.clone();
                    let commit = on_board_width_commit.clone();
                    move |_: &MouseUpEvent, window, cx| {
                        let committed = st.update(cx, |s, cx| {
                            if !s.dragging_splitter {
                                return None;
                            }
                            s.dragging_splitter = false;
                            let width = s.board_width;
                            cx.notify();
                            Some(width)
                        });
                        if let Some(width) = committed {
                            commit(width, window, cx);
                        }
                    }
                })
                .v_flex()
                .gap(px(12.0));

            if st.loading {
                return body
                    .child(div().text_body().text_color(p.muted).child(I18n::t(
                        locale,
                        "recurring-mistakes",
                        "loadingPractice",
                    )))
                    .into_any_element();
            }
            if let Some(err) = &st.error {
                body = body.child(
                    StatusBanner::new("mistake-practice-err", BannerKind::Error, err.clone())
                        .palette(p),
                );
            }
            let Some(q) = st.current() else {
                if st.items.is_empty() {
                    return body
                        .child(div().text_body().text_color(p.muted).child(I18n::t(
                            locale,
                            "recurring-mistakes",
                            "noQuestions",
                        )))
                        .into_any_element();
                }
                return body
                    .child(render_mistake_practice_summary(
                        st,
                        on_add_references_to_deck.clone(),
                        p,
                        locale,
                    ))
                    .into_any_element();
            };

            let answered = st.attempt.is_some() || st.revealed.is_some();
            let loc_line = I18n::format(
                locale,
                "recurring-mistakes",
                "location",
                &[
                    ("game", Param::from(q.reference.game_no)),
                    ("decision", Param::from(q.reference.decision_no)),
                ],
            );

            let mut controls = div()
                .v_flex()
                .gap(px(10.0))
                .w(px(MISTAKE_PRACTICE_CONTROLS_WIDTH))
                .flex_shrink_0();
            controls = controls.child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_meta()
                            .tabular_nums()
                            .text_color(p.muted)
                            .child(format!(
                                "{} / {} · {loc_line}",
                                st.index + 1,
                                st.items.len()
                            )),
                    )
                    .child({
                        let ref_clone = q.reference.clone();
                        let on_add = on_add_references_to_deck.clone();
                        let link = AnalysisLink::from_mistake(q);
                        let on_open = on_open_in_analysis.clone();
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                ActionButton::new("mistake-practice-add-deck")
                                    .icon(ActionIconName::Deck)
                                    .tooltip(I18n::t(locale, "player-insights", "addToDeck"))
                                    .variant(ActionButtonVariant::Ghost)
                                    .dense_nav()
                                    .palette(p)
                                    .on_click(move |_, window, cx| {
                                        on_add(vec![ref_clone.clone()], window, cx)
                                    }),
                            )
                            .when(!link.match_id.is_nil(), |row| {
                                row.child(
                                    ActionButton::new("mistake-practice-open-analysis")
                                        .icon(ActionIconName::Open)
                                        .tooltip(I18n::t(locale, "study", "openInAnalysis"))
                                        .variant(ActionButtonVariant::Ghost)
                                        .dense_nav()
                                        .palette(p)
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            on_open(link, window, cx);
                                        }),
                                )
                            })
                    }),
            );

            if !answered {
                match q.kind.as_str() {
                    "checker" => {
                        let st_undo = st_body.clone();
                        let can_undo = st
                            .checker
                            .as_ref()
                            .is_some_and(CheckerExerciseController::has_steps);
                        controls = controls.child(
                            ActionButton::new("mistake-practice-undo")
                                .icon(ActionIconName::Undo)
                                .label(I18n::t(locale, "play", "undo"))
                                .shortcut("Z")
                                .disabled(!can_undo || st.busy)
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    st_undo.update(cx, |s, cx| {
                                        if let Some(c) = s.checker.as_mut() {
                                            c.undo_step();
                                        }
                                        s.sync_board(cx);
                                        cx.notify();
                                    });
                                }),
                        );
                    }
                    "cube_offer" => {
                        let state = st_body.clone();
                        controls = controls.child(cube_offer_radios(
                            locale,
                            st.selected_cube_offer,
                            true,
                            std::rc::Rc::new(move |answer, _, cx| {
                                state.update(cx, |s, cx| {
                                    s.selected_cube_offer = Some(answer);
                                    cx.notify();
                                });
                            }),
                        ));
                    }
                    "cube_response" => {
                        let state = st_body.clone();
                        controls = controls.child(cube_response_radios(
                            locale,
                            st.selected_cube_response,
                            true,
                            std::rc::Rc::new(move |answer, _, cx| {
                                state.update(cx, |s, cx| {
                                    s.selected_cube_response = Some(answer);
                                    cx.notify();
                                });
                            }),
                        ));
                    }
                    _ => {}
                }

                let can_check = st.build_pending_answer().is_some() && !st.busy;
                let cb_chk = on_check.clone();
                let cb_rev = on_reveal.clone();
                let st_chk = st_body.clone();
                let st_rev = st_body.clone();
                controls = controls.child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(
                            ActionButton::new("mistake-practice-check")
                                .icon(ActionIconName::Confirm)
                                .label(I18n::t(locale, "learning", "checkAnswer"))
                                .shortcut("Enter")
                                .primary()
                                .disabled(!can_check)
                                .palette(p)
                                .on_click(move |_, window, cx| cb_chk(st_chk.clone(), window, cx)),
                        )
                        .child(
                            ActionButton::new("mistake-practice-reveal")
                                .icon(ActionIconName::Solution)
                                .label(I18n::t(locale, "recurring-mistakes", "reveal"))
                                .shortcut("A")
                                .disabled(st.busy)
                                .palette(p)
                                .on_click(move |_, window, cx| cb_rev(st_rev.clone(), window, cx)),
                        ),
                );
            } else {
                if let Some(att) = &st.attempt {
                    controls = controls.child(render_practice_evaluation_card(
                        "mistake-practice-eval",
                        &att.evaluation,
                        p,
                        cx,
                    ));
                }
                let orig = st
                    .attempt
                    .as_ref()
                    .map(|a| &a.original)
                    .or(st.revealed.as_ref());
                if let Some(ans) = orig {
                    controls = controls.child(
                        div()
                            .v_flex()
                            .gap(px(4.0))
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.surface_alt)
                            .child(div().text_label().text_color(p.muted).child(I18n::t(
                                locale,
                                "recurring-mistakes",
                                "originalAnalysis",
                            )))
                            .child(div().text_body().text_color(p.text).child(format!(
                                "{}: {} · {}: {}",
                                I18n::t(locale, "recurring-mistakes", "best"),
                                localize_decision(locale, &ans.best),
                                I18n::t(locale, "recurring-mistakes", "played"),
                                localize_decision(locale, &ans.played)
                            )))
                            .child(div().text_meta().tabular_nums().text_color(p.muted).child(
                                format!(
                                    "Δ {} EMG · {} · {} ({})",
                                    format_decimal(locale, ans.equity_loss, 3, 3),
                                    engine_display_name(&ans.engine),
                                    source_label(locale, ans.source),
                                    ans.depth.as_deref().unwrap_or_else(|| I18n::t(
                                        locale,
                                        "recurring-mistakes",
                                        "unknownDepth"
                                    ))
                                ),
                            )),
                    );

                    // MoveExplanationView for checker decisions
                    if q.kind == "checker"
                        && q.position.board.len() == 26
                        && q.position.dice.len() == 2
                    {
                        let mut board = [0i32; 26];
                        board.copy_from_slice(&q.position.board);
                        let compared = st
                            .attempt
                            .as_ref()
                            .map(|a| a.evaluation.chosen.as_str())
                            .filter(|s| !s.is_empty() && *s != ans.best.as_str())
                            .unwrap_or(ans.played.as_str());
                        if !ans.best.is_empty()
                            && !compared.is_empty()
                            && ans.best != compared
                            && let Ok(expl) = explain_checker_plays(
                                board,
                                q.position.player,
                                [q.position.dice[0], q.position.dice[1]],
                                &ans.best,
                                compared,
                            )
                        {
                            controls = controls.child(
                                MoveExplanationView::from_explanation(
                                    "mistake-practice-move-explanation",
                                    &ans.best,
                                    compared,
                                    &expl,
                                    None,
                                    None,
                                )
                                .palette(p),
                            );
                        }
                    }

                    // CubeDecisionDetailsView for cube decisions
                    if matches!(q.kind.as_str(), "cube_offer" | "cube_response") {
                        let cube_eval = st
                            .attempt
                            .as_ref()
                            .and_then(|a| a.evaluation.cube_evaluation.as_ref())
                            .map(cube_eval_to_view_data);
                        controls = controls.child(
                            CubeDecisionDetailsView::new(
                                "mistake-practice-cube-details",
                                usize::try_from(q.position.player).unwrap_or(0),
                                q.kind == "cube_response",
                                [
                                    SharedString::from(q.players[0].clone()),
                                    SharedString::from(q.players[1].clone()),
                                ],
                            )
                            .match_id(q.position.gnubg_match_id.clone())
                            .evaluation(cube_eval)
                            .palette(p),
                        );
                    }
                }
            }

            let mut board_pane = div()
                .id("mistake-practice-board-pane")
                .test_support()
                .v_flex()
                .gap(px(8.0))
                .w(px(board_width as f32))
                .flex_shrink_0();
            if let Some(ctx_strip) = render_match_context_strip(
                "mistake-practice-match-context",
                &q.position,
                &q.players,
                &q.kind,
                None,
                None,
                locale,
                p,
            ) {
                board_pane = board_pane.child(ctx_strip);
            }
            board_pane = board_pane.child(
                div()
                    .id("mistake-practice-board-canvas-frame")
                    .test_support()
                    .h(px(board_h))
                    .w_full()
                    .rounded(px(8.0))
                    .overflow_hidden()
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .child(st.board_view.clone()),
            );
            if answered && q.kind == "checker" {
                let st_target = st_body.clone();
                let st_mode = st_body.clone();
                board_pane = board_pane
                    .child(move_preview_radios(
                        "mistake-practice-arrow-target",
                        st.arrow_target,
                        [
                            (
                                ArrowComparisonTarget::BestPlay,
                                I18n::t(locale, "learning", "best"),
                            ),
                            (
                                ArrowComparisonTarget::YourMove,
                                I18n::t(locale, "learning", "chosenAnswer"),
                            ),
                        ],
                        move |target, _, cx| {
                            st_target.update(cx, |s, cx| {
                                s.arrow_target = target;
                                s.sync_board(cx);
                                cx.notify();
                            });
                        },
                    ))
                    .child(
                        PreviewBoardControls::new(
                            "mistake-practice-preview-controls",
                            st.preview_mode,
                        )
                        .palette(p)
                        .on_mode(move |mode, _, cx| {
                            st_mode.update(cx, |s, cx| {
                                s.preview_mode = mode;
                                s.sync_board(cx);
                                cx.notify();
                            });
                        }),
                    );
            }

            let resize = StudyBoardResizeProps {
                board_width,
                viewport_width: f32::from(vp.width),
                dragging: dragging_splitter,
                splitter_focus,
                on_start_drag: std::rc::Rc::new({
                    let st = st_body.clone();
                    move |start_x, start_width, _, cx| {
                        st.update(cx, |s, cx| {
                            s.dragging_splitter = true;
                            s.drag_start_x = start_x;
                            s.drag_start_width = start_width;
                            cx.notify();
                        });
                    }
                }),
                on_reset_width: reset_width,
            };
            let splitter = render_study_board_splitter(
                "mistake-practice-board-splitter",
                board_width,
                &resize,
                locale,
                p,
            );

            body.child(
                div()
                    .h_flex()
                    .items_stretch()
                    .gap(px(12.0))
                    .w_full()
                    .child(board_pane)
                    .child(splitter)
                    .child(controls),
            )
            .into_any_element()
        },
        Some(move |_: &mut Window, cx: &mut App| {
            let p = NeonTheme::current_palette(cx);
            let locale = current_locale(cx);
            let st = st_footer.read(cx);
            let answered = st.attempt.is_some() || st.revealed.is_some();
            let has_more = st.index + 1 < st.items.len();
            let st_next = st_footer.clone();
            let cb_next = on_next_footer.clone();
            div()
                .h_flex()
                .gap(px(8.0))
                .child(
                    ActionButton::new("mistake-practice-close")
                        .label(I18n::t(locale, "recurring-mistakes", "close"))
                        .palette(p)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .when(answered, |this| {
                    this.child(
                        ActionButton::new("mistake-practice-next")
                            .icon(ActionIconName::Next)
                            .label(I18n::t(
                                locale,
                                "recurring-mistakes",
                                if has_more { "next" } else { "finish" },
                            ))
                            .shortcut("Enter")
                            .primary()
                            .palette(p)
                            .on_click(move |_, window, cx| cb_next(st_next.clone(), window, cx)),
                    )
                })
                .into_any_element()
        }),
        on_close,
    );
    modal_focus_init.focus(window, cx);
}

#[derive(Default)]
struct PracticeSummary {
    attempted: usize,
    best: usize,
    practice_loss: f64,
    original_loss: f64,
}

impl PracticeSummary {
    fn from_outcomes(outcomes: &[MistakePracticeOutcome]) -> Self {
        let mut stats = Self::default();
        for outcome in outcomes {
            let Some(loss) = outcome.practice_loss.filter(|_| !outcome.revealed_only) else {
                continue;
            };
            stats.attempted += 1;
            stats.best += usize::from(matches!(
                outcome.verdict,
                Some(PracticeVerdict::Best | PracticeVerdict::Forced)
            ));
            stats.practice_loss += loss;
            stats.original_loss += outcome.original_loss;
        }
        stats
    }

    fn average_losses(&self) -> Option<(f64, f64)> {
        let n = self.attempted as f64;
        (self.attempted > 0).then(|| (self.original_loss / n, self.practice_loss / n))
    }
}

#[test]
fn revealed_answers_do_not_change_either_loss_average() {
    let revealed = MistakePracticeOutcome {
        reference: MistakeReference {
            job_id: None,
            imported_analysis_id: None,
            game_no: 1,
            decision_no: 1,
        },
        verdict: None,
        original_loss: 0.5,
        practice_loss: None,
        revealed_only: true,
    };
    let attempted = MistakePracticeOutcome {
        original_loss: 0.1,
        practice_loss: Some(0.1),
        revealed_only: false,
        ..revealed.clone()
    };
    assert_eq!(
        PracticeSummary::from_outcomes(std::slice::from_ref(&revealed)).average_losses(),
        None
    );
    assert_eq!(
        PracticeSummary::from_outcomes(&[attempted, revealed]).average_losses(),
        Some((0.1, 0.1))
    );
}

fn render_mistake_practice_summary(
    st: &MistakePracticeModalState,
    on_add_missed: UiCallback<Vec<MistakeReference>>,
    p: NeonPalette,
    locale: Locale,
) -> impl IntoElement {
    let stats = PracticeSummary::from_outcomes(&st.outcomes);
    let accuracy = stats.best as f64 / stats.attempted.max(1) as f64;
    let averages = stats.average_losses();
    let avg_original_loss = averages.map(|(original, _)| original);
    let avg_practice_loss = averages.map(|(_, practice)| practice);
    let improvement = averages.map(|(original, practice)| original - practice);
    let missed = st.missed_references();

    let mut card = div()
        .id("mistake-practice-summary")
        .test_support()
        .v_flex()
        .gap(px(12.0))
        .p(px(16.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(p.border)
        .bg(p.surface_alt)
        .child(div().text_dialog().text_color(p.text).child(I18n::t(
            locale,
            "recurring-mistakes",
            "complete",
        )))
        .child(
            div()
                .h_flex()
                .flex_wrap()
                .gap(px(16.0))
                .child(summary_stat(
                    I18n::t(locale, "card-practice", "correct"),
                    format!(
                        "{} / {} ({})",
                        stats.best,
                        stats.attempted,
                        format_percent(locale, accuracy, 0)
                    ),
                    p.text,
                    p,
                ))
                .child(summary_stat(
                    I18n::t(locale, "study", "practiceAvgLoss"),
                    avg_practice_loss
                        .map(|v| format_decimal(locale, v, 3, 3))
                        .unwrap_or_else(|| "—".to_string()),
                    p.text,
                    p,
                ))
                .child(summary_stat(
                    I18n::t(locale, "study", "originalAvgLoss"),
                    avg_original_loss
                        .map(|v| format_decimal(locale, v, 3, 3))
                        .unwrap_or_else(|| "—".to_string()),
                    p.muted,
                    p,
                ))
                .when_some(improvement, |row, delta| {
                    let (txt, color) = if delta >= 0.0 {
                        (
                            format!("−{} EMG", format_decimal(locale, delta, 3, 3)),
                            p.success_text,
                        )
                    } else {
                        (
                            format!("+{} EMG", format_decimal(locale, -delta, 3, 3)),
                            p.danger_text,
                        )
                    };
                    row.child(summary_stat(
                        I18n::t(locale, "study", "improvementDelta"),
                        txt,
                        color,
                        p,
                    ))
                }),
        );

    if !missed.is_empty() {
        let missed_count = missed.len() as i64;
        card = card.child(
            ActionButton::new("mistake-practice-add-missed-to-deck")
                .icon(ActionIconName::Deck)
                .label(I18n::format(
                    locale,
                    "study",
                    "addMissedToDeck",
                    &[("count", Param::from(missed_count))],
                ))
                .primary()
                .palette(p)
                .on_click(move |_, window, cx| on_add_missed(missed.clone(), window, cx)),
        );
    }

    card
}

fn summary_stat(
    label: &str,
    value: String,
    value_color: gpui_kit::Hsla,
    p: NeonPalette,
) -> impl IntoElement {
    div()
        .v_flex()
        .gap(px(2.0))
        .child(
            div()
                .text_micro()
                .text_color(p.muted)
                .child(label.to_string()),
        )
        .child(
            div()
                .text_subject()
                .font_weight(FontWeight::SEMIBOLD)
                .tabular_nums()
                .text_color(value_color)
                .child(value),
        )
}
