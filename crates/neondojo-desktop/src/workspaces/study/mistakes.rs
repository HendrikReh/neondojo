//! Study → Recurring Mistakes sub-tab + interactive `RecurringMistakePractice` modal
//! + unanalyzed matches drawer.

use super::common::{
    ALL_GAME_PLANS, CheckerExerciseController, DEFAULT_STUDY_BOARD_WIDTH, MAX_STUDY_BOARD_WIDTH,
    MIN_STUDY_BOARD_WIDTH, MISTAKE_PRACTICE_CONTROLS_WIDTH, UiAction, UiCallback, UiCallback2,
    clamp_mistake_practice_board_width_for_viewport, cube_offer_radios, cube_response_radios,
    game_plan_label, independent_only_checkbox, mistake_kind_label,
    mistake_practice_modal_width_px, position_to_board_position, preview_for_notation,
    study_board_height_px,
};
use super::fsrs_review::{
    StudyBoardResizeProps, render_practice_evaluation_card, render_study_board_splitter,
};
use crate::i18n::current_locale;
use crate::keybindings::{
    CTX_STUDY_EXERCISE, SplitterGrow, SplitterGrowFast, SplitterMax, SplitterMin, SplitterReset,
    SplitterShrink, SplitterShrinkFast,
};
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
    App, AppContext, Entity, FocusHandle, FontWeight, InteractiveElement, IntoElement, MouseButton,
    MouseMoveEvent, MouseUpEvent, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    TestSupportExt, Window, base::StyledExt, component::WindowExt, div, prelude::FluentBuilder, px,
    uniform_list,
};
use neondojo::databases::Database;
use neondojo::facade::BackendFacade;
use neondojo::game_plan::GamePlan;
use neondojo::model::MatchSummary;
use neondojo::practice::evaluation::{CubeOfferAction, CubeResponseAction, PracticeAnswer};
use neondojo::recurring_mistakes::{
    MistakeAnswer, MistakeAttempt, MistakeKind, MistakePracticeQuestion, MistakeSource, Mistakes,
    MistakesQuery,
};
use neondojo_board::{BoardView, BoardViewMode};
use neondojo_i18n::{
    I18n, Locale, Param, format_decimal, format_int, format_percent, localize_decision,
    parse_localized_decimal,
};
use uuid::Uuid;

/// Interactive state for Study → Recurring Mistakes.
pub struct RecurringMistakesState {
    pub databases: std::rc::Rc<[Database]>,
    pub database_id: Option<Uuid>,
    pub game_plan: Option<GamePlan>,
    pub min_loss_input: Entity<DecimalInput>,
    pub min_loss_canonical: String,
    pub data: Option<Mistakes>,
    pub loading: bool,
    pub error: Option<String>,
    pub unanalyzed: Vec<MatchSummary>,
    pub unanalyzed_open: bool,
    pub unanalyzed_loading: bool,
    pub unanalyzed_error: Option<String>,
}

impl RecurringMistakesState {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let locale = current_locale(cx);
        let sep = decimal_separator_for_locale(locale.code());
        let cfg = DecimalInputConfig::new("mistakes-min-loss", 0.01)
            .min(0.0)
            .max(1000.0)
            .separator(sep)
            .width(96.0);
        let min_loss_input = cx.new(|cx| DecimalInput::new(cfg, "0.08", None, window, cx));
        Self {
            databases: Default::default(),
            database_id: None,
            game_plan: None,
            min_loss_input,
            min_loss_canonical: "0.08".to_string(),
            data: None,
            loading: false,
            error: None,
            unanalyzed: Vec::new(),
            unanalyzed_open: false,
            unanalyzed_loading: false,
            unanalyzed_error: None,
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
            min_loss: self.parsed_min_loss(cx).or(Some(0.08)),
            independent_only: Some(independent_only),
            resolve: configured_player,
        }
    }
}

pub struct MistakesCallbacks {
    pub on_select_database: UiCallback<Option<Uuid>>,
    pub on_select_game_plan: UiCallback<Option<GamePlan>>,
    pub on_set_independent: UiCallback<bool>,
    pub on_refresh: UiAction,
    pub on_practice_group: UiCallback2<GamePlan, MistakeKind>,
    pub on_toggle_unanalyzed: UiAction,
    pub on_open_match: UiCallback<Uuid>,
    pub on_open_player: UiCallback<String>,
    pub on_analyze_matches: UiCallback<Vec<Uuid>>,
}

/// Renders Study → Recurring Mistakes (filters, unanalyzed matches drawer, group table).
pub fn render_recurring_mistakes(
    state: &RecurringMistakesState,
    scope_pickers: impl IntoElement,
    selected_player: &str,
    independent_only: bool,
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
    if independent_only {
        chips.push(AppliedFilterChip::new(
            "independent",
            I18n::t(locale, "recurring-mistakes", "independentOnly"),
        ));
    }

    let on_rm_db = cb.on_select_database.clone();
    let on_rm_gp = cb.on_select_game_plan.clone();
    let on_rm_ind = cb.on_set_independent.clone();
    let on_clr_db = cb.on_select_database.clone();
    let on_clr_gp = cb.on_select_game_plan.clone();
    let on_clr_ind = cb.on_set_independent.clone();

    let filters_card = div()
        .id("study-mistakes-filters")
        .test_support()
        .v_flex()
        .gap(px(10.0))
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
                    cb.on_set_independent,
                )),
        )
        .when(!chips.is_empty(), |this| {
            this.child(
                AppliedFilterChips::new("mistakes-applied-chips", chips)
                    .palette(palette)
                    .on_remove(move |id, window, cx| match id {
                        "db" => on_rm_db(None, window, cx),
                        "plan" => on_rm_gp(None, window, cx),
                        "independent" => on_rm_ind(false, window, cx),
                        _ => {}
                    })
                    .on_clear_all(move |window, cx| {
                        on_clr_db(None, window, cx);
                        on_clr_gp(None, window, cx);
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
                        "{} vs {} ({} pt)",
                        m.white, m.black, m.match_length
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
        (Fill(80.), I18n::t(locale, "game-plan", "title")),
        (Fixed(140.), I18n::t(locale, "recurring-mistakes", "kind")),
        (
            Fixed(70.),
            I18n::t(locale, "recurring-mistakes", "occurrences"),
        ),
        (Fixed(64.), I18n::t(locale, "recurring-mistakes", "matches")),
        (
            Fixed(88.),
            I18n::t(locale, "recurring-mistakes", "errorRate"),
        ),
        (
            Fixed(90.),
            I18n::t(locale, "recurring-mistakes", "lossPer100"),
        ),
        (Fixed(110.), I18n::t(locale, "recurring-mistakes", "trend")),
        (Fixed(92.), I18n::t(locale, "library", "actions")),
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
            // Headings follow their values: text starts left, numbers and
            // the Practice button end right.
            |(idx, (width, label))| {
                width.apply(match idx {
                    0 | 1 => layout.heading(idx, label, palette),
                    2..=6 => layout.heading_end(idx, label, palette),
                    _ => layout.head_end(idx, label, palette),
                })
            },
        )),
    );

    struct PreparedMistakeGroup {
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        count: usize,
        match_count: usize,
        rate_txt: String,
        loss100_txt: String,
        trend_txt: String,
    }
    let groups: Vec<PreparedMistakeGroup> = layout
        .sorted(&data.groups, |group, col| {
            use table::SortKey as Key;
            let rates = group.rates.as_ref();
            match col {
                0 => Key::text(game_plan_label(locale, group.game_plan)),
                1 => Key::text(mistake_kind_label(locale, group.mistake_kind)),
                2 => Key::number(group.count as f64),
                3 => Key::number(group.match_count as f64),
                4 => Key::optional(rates.map(|rates| rates.error_rate)),
                5 => Key::optional(
                    rates
                        .filter(|rates| !rates.small_sample)
                        .map(|rates| rates.loss_per_100),
                ),
                6 => Key::optional(
                    rates
                        .and_then(|rates| rates.trend.as_ref())
                        .map(|trend| trend.recent_error_rate - trend.earlier_error_rate),
                ),
                _ => Key::Missing,
            }
        })
        .into_iter()
        .map(|group| {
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
                count: group.count,
                match_count: group.match_count,
                rate_txt,
                loss100_txt,
                trend_txt,
            }
        })
        .collect();
    let group_count = groups.len();
    let groups = std::sync::Arc::new(groups);
    let on_practice_group = cb.on_practice_group.clone();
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
                let on_practice = on_practice_group.clone();

                out.push(
                    table::row(
                        SharedString::from(format!("mistakes-group-row-{idx}")),
                        idx + 2,
                        palette,
                    )
                    .tabular_nums()
                    .text_color(palette.text)
                    .child(
                        cell(1)
                            .font_weight(FontWeight::MEDIUM)
                            .child(game_plan_label(locale, gp)),
                    )
                    .child(cell(2).child(mistake_kind_label(locale, mk)))
                    .child(
                        cell(3)
                            .text_right()
                            .child(format_int(locale, group.count as i64)),
                    )
                    .child(
                        cell(4)
                            .text_right()
                            .child(format_int(locale, group.match_count as i64)),
                    )
                    .child(cell(5).text_right().child(group.rate_txt.clone()))
                    .child(cell(6).text_right().child(group.loss100_txt.clone()))
                    .child(
                        cell(7)
                            .text_right()
                            .text_color(palette.muted)
                            .child(group.trend_txt.clone()),
                    )
                    .child(
                        cell(8).h_flex().justify_end().child(
                            ActionButton::new(SharedString::from(format!(
                                "mistakes-practice-{idx}"
                            )))
                            .icon(ActionIconName::Play)
                            .label(I18n::t(locale, "recurring-mistakes", "practice"))
                            .palette(palette)
                            .on_click(move |_, window, cx| on_practice(gp, mk, window, cx)),
                        ),
                    ),
                );
            }
            out
        },
    )
    .w_full()
    .h(list_height);

    let table = table.child(rows_list);

    root.child(table::scroll("study-mistakes-scroll", table))
}

// ── Interactive `RecurringMistakePractice` Modal ─────────────────────────────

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
    pub board_view: Entity<BoardView>,
    pub board_width: u32,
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

    pub fn load_current_question(&mut self, facade: Option<&BackendFacade>, cx: &mut App) {
        self.attempt = None;
        self.revealed = None;
        self.selected_cube_offer = None;
        self.selected_cube_response = None;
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
            let best = self
                .attempt
                .as_ref()
                .map(|a| a.evaluation.best.as_str())
                .or_else(|| self.revealed.as_ref().map(|r| r.best.as_str()));
            best.and_then(|n| preview_for_notation(&q.position, n))
        } else {
            None
        };
        let mode = if preview.is_some() {
            BoardViewMode::Arrows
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
        on_board_width_commit,
        on_close,
    } = cb;
    let locale = current_locale(cx);
    let title = state.read(cx).title.clone();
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
            let splitter_focus = st.splitter_focus.clone();

            let mut body = div()
                .id("recurring-mistake-practice-modal")
                .test_support()
                .key_context(CTX_STUDY_EXERCISE)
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
                            // The centered dialog grows/shrinks symmetrically with board_width,
                            // so a 2× width delta keeps the splitter handle 1:1 under the cursor.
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
                let msg = if st.items.is_empty() {
                    I18n::t(locale, "recurring-mistakes", "noQuestions")
                } else {
                    I18n::t(locale, "recurring-mistakes", "complete")
                };
                return body
                    .child(div().text_body().text_color(p.muted).child(msg))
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
            controls = controls.child(div().text_meta().tabular_nums().text_color(p.muted).child(
                format!("{} / {} · {loc_line}", st.index + 1, st.items.len()),
            ));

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
                            false,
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
                            false,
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
                                .primary()
                                .disabled(!can_check)
                                .palette(p)
                                .on_click(move |_, window, cx| cb_chk(st_chk.clone(), window, cx)),
                        )
                        .child(
                            ActionButton::new("mistake-practice-reveal")
                                .icon(ActionIconName::Solution)
                                .label(I18n::t(locale, "recurring-mistakes", "reveal"))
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
                                    "Δ {} EMG · {} ({})",
                                    format_decimal(locale, ans.equity_loss, 3, 3),
                                    source_label(locale, ans.source),
                                    ans.depth.as_deref().unwrap_or_else(|| I18n::t(
                                        locale,
                                        "recurring-mistakes",
                                        "unknownDepth"
                                    ))
                                ),
                            )),
                    );
                }
            }

            let board_pane = div()
                .id("mistake-practice-board-pane")
                .test_support()
                .v_flex()
                .w(px(board_width as f32))
                .flex_shrink_0()
                .child(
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
                on_reset_width: std::rc::Rc::new({
                    let st = st_body.clone();
                    let commit = on_board_width_commit.clone();
                    move |window, cx| {
                        let next = st.update(cx, |s, cx| {
                            let w = s.set_board_width(DEFAULT_STUDY_BOARD_WIDTH, window);
                            cx.notify();
                            w
                        });
                        commit(next, window, cx);
                    }
                }),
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
            let cb_next = on_next.clone();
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
                            .primary()
                            .palette(p)
                            .on_click(move |_, window, cx| cb_next(st_next.clone(), window, cx)),
                    )
                })
                .into_any_element()
        }),
        on_close,
    );
}
