//! Study → Overview sub-tab: next-action recommender, today's due/new breakdown,
//! editable `new_cards_per_day` (`0..=1000`), top-3 recurring mistake groups,
//! and player / `independent_only` filter persisted in `LocalUiState::study`.

use super::common::{
    MAX_NEW_CARDS_PER_DAY, UiAction, UiCallback, UiCallback2, clamp_new_cards_per_day,
    format_due_count, game_plan_from_str, game_plan_label, independent_only_checkbox,
    mistake_kind_from_str, mistake_kind_label, parse_and_clamp_new_cards_per_day,
};
use crate::i18n::current_locale;
use crate::local_state::LocalUiState;
use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::icons::ActionIconName;
use gpui_kit::{
    App, AppContext, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    base::StyledExt,
    component::{
        input::{Input, InputState},
        tooltip::Tooltip,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::game_plan::GamePlan;
use neondojo::learning::{LearningSummary, StudyDeck, TransferRequest, TransferSummary};
use neondojo::recurring_mistakes::{
    MistakeGroup, MistakeKind, MistakePracticeDay, MistakeRates, Mistakes,
};
use neondojo::study::StudyReportSummary;
use neondojo_i18n::{
    I18n, Param, format_datetime_medium_local, format_datetime_short_local, format_decimal,
    format_int, format_naive_date_medium, format_percent, format_pr,
};
use std::cmp::Ordering;
use uuid::Uuid;

/// Card queue availability input to [`recommend_study_action`].
#[derive(Debug, Clone)]
pub enum OverviewCardsInput<'a> {
    Loading,
    Error,
    Ready { deck: Option<&'a StudyDeck> },
}

/// Recurring mistakes availability input to [`recommend_study_action`].
#[derive(Clone)]
pub enum OverviewMistakesInput<'a> {
    Loading,
    Error,
    ChoosePlayer,
    Ready { group: Option<&'a MistakeGroup> },
}

/// Recommended next study step for the Study overview.
#[derive(Debug, Clone, PartialEq)]
pub enum RecommendedStudyAction {
    Deck {
        deck_id: Uuid,
        deck_name: String,
    },
    Mistake {
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        match_count: usize,
        decision_count: usize,
        loss_per_100: f64,
    },
    ChoosePlayer,
    OpenCards,
    Loading,
    Unavailable,
}

/// Matches configured player name case-insensitively against `players` when unique.
pub fn default_study_player(configured: &str, players: &[String]) -> String {
    let needle = configured.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return String::new();
    }
    let matches: Vec<&String> = players
        .iter()
        .filter(|p| p.trim().to_ascii_lowercase() == needle)
        .collect();
    if matches.len() == 1 {
        matches[0].clone()
    } else {
        String::new()
    }
}

fn ranked_loss(group: &MistakeGroup) -> f64 {
    match &group.rates {
        Some(rates) if !rates.small_sample => rates.loss_per_100,
        _ => -1.0,
    }
}

/// Ranks recurring mistake groups spanning at least 2 matches by `loss_per_100`
/// (excluding small samples), then `total_loss`, `match_count`, `count`, and key.
pub fn rank_mistake_groups(groups: &[MistakeGroup]) -> Vec<&MistakeGroup> {
    let mut eligible: Vec<&MistakeGroup> = groups.iter().filter(|g| g.match_count >= 2).collect();
    eligible.sort_by(|a, b| {
        ranked_loss(b)
            .total_cmp(&ranked_loss(a))
            .then_with(|| b.total_loss.total_cmp(&a.total_loss))
            .then_with(|| b.match_count.cmp(&a.match_count))
            .then_with(|| b.count.cmp(&a.count))
            .then_with(|| {
                let ak = format!("{:?}:{:?}", a.game_plan, a.mistake_kind);
                let bk = format!("{:?}:{:?}", b.game_plan, b.mistake_kind);
                ak.cmp(&bk)
            })
            .then(Ordering::Equal)
    });
    eligible
}

/// Pure next-action recommender for the Study overview.
pub fn recommend_study_action(
    cards: OverviewCardsInput<'_>,
    mistakes: OverviewMistakesInput<'_>,
) -> RecommendedStudyAction {
    if let OverviewCardsInput::Ready { deck: Some(deck) } = cards {
        return RecommendedStudyAction::Deck {
            deck_id: deck.id,
            deck_name: deck.name.clone(),
        };
    }
    if matches!(cards, OverviewCardsInput::Loading)
        || matches!(mistakes, OverviewMistakesInput::Loading)
    {
        return RecommendedStudyAction::Loading;
    }
    if let OverviewMistakesInput::Ready { group: Some(group) } = mistakes
        && group.match_count >= 2
        && let Some(MistakeRates {
            small_sample: false,
            loss_per_100,
            decision_count,
            ..
        }) = group.rates
    {
        return RecommendedStudyAction::Mistake {
            game_plan: group.game_plan,
            mistake_kind: group.mistake_kind,
            match_count: group.match_count,
            decision_count,
            loss_per_100,
        };
    }
    if matches!(mistakes, OverviewMistakesInput::ChoosePlayer) {
        return RecommendedStudyAction::ChoosePlayer;
    }
    if matches!(cards, OverviewCardsInput::Error)
        || matches!(mistakes, OverviewMistakesInput::Error)
    {
        return RecommendedStudyAction::Unavailable;
    }
    RecommendedStudyAction::OpenCards
}

/// Interactive state for Study → Overview.
pub struct StudyOverviewState {
    pub horizon: usize,
    pub transfers: Vec<TransferSummary>,
    pub summary: Option<LearningSummary>,
    pub summary_loading: bool,
    pub summary_error: Option<String>,
    pub new_cards_per_day: i32,
    pub new_cards_input: Entity<InputState>,
    /// Queued value from an async overview fetch to sync into `new_cards_input` on next window frame.
    pub pending_input_sync: Option<i32>,
    pub saving_preferences: bool,
    pub preferences_notice: Option<String>,
    pub mistakes: Option<Mistakes>,
    pub mistakes_loading: bool,
    pub mistakes_error: Option<String>,
    pub recent_reports: Vec<StudyReportSummary>,
    pub recent_practice_days: Vec<MistakePracticeDay>,
}

impl StudyOverviewState {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let default_limit = 10;
        let new_cards_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("10")
                .default_value(default_limit.to_string())
        });
        Self {
            horizon: 7,
            transfers: vec![],
            summary: None,
            summary_loading: false,
            summary_error: None,
            new_cards_per_day: default_limit,
            new_cards_input,
            pending_input_sync: None,
            saving_preferences: false,
            preferences_notice: None,
            mistakes: None,
            mistakes_loading: false,
            mistakes_error: None,
            recent_reports: Vec::new(),
            recent_practice_days: Vec::new(),
        }
    }

    pub fn sync_new_cards_input(&mut self, value: i32, window: &mut Window, cx: &mut App) {
        let clamped = clamp_new_cards_per_day(value);
        self.new_cards_per_day = clamped;
        self.pending_input_sync = None;
        self.new_cards_input.update(cx, |state, cx| {
            state.set_value(clamped.to_string(), window, cx);
        });
    }

    pub fn draft_new_cards_per_day(&self, cx: &App) -> Option<i32> {
        parse_and_clamp_new_cards_per_day(self.new_cards_input.read(cx).value().as_ref())
    }
}

/// Callbacks wired from `StudyWorkspace` into the Overview renderer.
pub struct OverviewCallbacks {
    pub on_horizon: UiCallback<usize>,
    pub on_goal: UiCallback2<Option<u8>, Option<u16>>,
    pub on_mixed: UiAction,
    pub on_follow_up: UiCallback<TransferRequest>,
    pub on_study_deck: UiCallback<Uuid>,
    pub on_open_flashcards: UiAction,
    pub on_open_mistakes: UiAction,
    pub on_practice_mistake: UiCallback2<GamePlan, MistakeKind>,
    pub on_save_new_cards_per_day: UiCallback<i32>,
    pub on_set_independent: UiCallback<bool>,
    pub on_refresh: UiAction,
    pub on_open_player_insights: UiCallback<String>,
    pub on_open_report: UiCallback<Uuid>,
    pub on_open_reports_tab: UiAction,
    pub on_open_history_tab: UiAction,
}

/// A newer test of the exact scope supersedes the older baseline.
pub(super) fn due_transfer<'a>(
    items: &'a [TransferSummary],
    player: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<&'a TransferSummary> {
    items
        .iter()
        .filter(|item| {
            let scope = &item.scope;
            scope.player == player
                && !scope.follow_up
                && item.scored > 0
                && now.signed_duration_since(item.completed_at) >= chrono::Duration::days(7)
                && !items.iter().any(|other| {
                    other.completed_at > item.completed_at
                        && other.scored > 0
                        && other.scope.player == scope.player
                        && other.scope.database_id == scope.database_id
                        && other.scope.game_plan == scope.game_plan
                        && other.scope.kind == scope.kind
                })
        })
        .min_by_key(|item| item.completed_at)
}

/// Renders Study → Overview.
#[allow(clippy::too_many_arguments)]
pub fn render_study_overview(
    state: &StudyOverviewState,
    player_picker: impl IntoElement,
    selected_player: &str,
    independent_only: bool,
    palette: NeonPalette,
    callbacks: OverviewCallbacks,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);

    let ranked = state
        .mistakes
        .as_ref()
        .map(|m| rank_mistake_groups(&m.groups))
        .unwrap_or_default();
    let top_three: Vec<&MistakeGroup> = ranked.iter().copied().take(3).collect();

    let cards_input = if state.summary_loading && state.summary.is_none() {
        OverviewCardsInput::Loading
    } else if state.summary_error.is_some() && state.summary.is_none() {
        OverviewCardsInput::Error
    } else {
        OverviewCardsInput::Ready {
            deck: state.summary.as_ref().and_then(|s| s.next_deck.as_ref()),
        }
    };

    let mistakes_input = if state.mistakes_loading && state.mistakes.is_none() {
        OverviewMistakesInput::Loading
    } else if state.mistakes_error.is_some() && state.mistakes.is_none() {
        OverviewMistakesInput::Error
    } else if selected_player.trim().is_empty() {
        OverviewMistakesInput::ChoosePlayer
    } else {
        OverviewMistakesInput::Ready {
            group: top_three.first().copied(),
        }
    };

    let recommendation = recommend_study_action(cards_input, mistakes_input);

    let top_leak = top_three
        .first()
        .copied()
        .map(|g| (g.game_plan, g.mistake_kind));
    let selected_player_trimmed = selected_player.trim().to_string();

    // ── Section 1: Compact Hero Next-Action Banner ──────────────────────────
    let mut next_card = div()
        .id("study-overview-next-action")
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
                .gap(px(8.0))
                .child(div().text_panel().text_color(palette.text).child(I18n::t(
                    locale,
                    "study-overview",
                    "next",
                )))
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(6.0))
                        .when(!selected_player_trimmed.is_empty(), |row| {
                            let player = selected_player_trimmed.clone();
                            let on_insights = callbacks.on_open_player_insights.clone();
                            row.child(
                                ActionButton::new("study-overview-open-insights")
                                    .icon(ActionIconName::Open)
                                    .label(I18n::t(locale, "study-overview", "openPlayerInsights"))
                                    .variant(ActionButtonVariant::Ghost)
                                    .palette(palette)
                                    .on_click(move |_, window, cx| {
                                        on_insights(player.clone(), window, cx)
                                    }),
                            )
                        })
                        .child({
                            let on_refresh = callbacks.on_refresh.clone();
                            ActionButton::new("study-overview-refresh")
                                .icon(ActionIconName::Refresh)
                                .tooltip(I18n::t(locale, "recurring-mistakes", "refresh"))
                                .variant(ActionButtonVariant::Ghost)
                                .dense_nav()
                                .palette(palette)
                                .on_click(move |_, window, cx| on_refresh(window, cx))
                        }),
                ),
        );

    let mut extra = div().h_flex().flex_wrap().gap(px(6.0));
    if state.summary.as_ref().is_some_and(|s| s.card_count > 0) {
        let run = callbacks.on_mixed.clone();
        extra = extra.child(
            ActionButton::new("study-mixed")
                .tab_stop()
                .palette(palette)
                .label(I18n::t(locale, "study", "blindMixed"))
                .on_click(move |_, w, cx| run(w, cx)),
        );
    }
    if let Some(baseline) = due_transfer(&state.transfers, selected_player, chrono::Utc::now()) {
        let mut scope = baseline.scope.clone();
        scope.follow_up = true;
        let start = callbacks.on_follow_up.clone();
        extra = extra.child(
            ActionButton::new("study-follow-up")
                .tab_stop()
                .palette(palette)
                .label(I18n::format(
                    locale,
                    "study",
                    "followReminder",
                    &[
                        (
                            "plan",
                            Param::from(game_plan_label(locale, scope.game_plan).to_string()),
                        ),
                        ("correct", Param::from(baseline.correct)),
                        ("total", Param::from(baseline.scored)),
                    ],
                ))
                .on_click(move |_, w, cx| start(scope.clone(), w, cx)),
        );
    }
    let mut extra = Some(extra);

    match recommendation {
        RecommendedStudyAction::Deck { deck_id, deck_name } => {
            let on_study = callbacks.on_study_deck.clone();
            let mut cta_row = div()
                .h_flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(
                    ActionButton::new("study-overview-study-due")
                        .icon(ActionIconName::Cards)
                        .label(I18n::t(locale, "study-overview", "studyDue"))
                        .primary()
                        .palette(palette)
                        .on_click(move |_, window, cx| on_study(deck_id, window, cx)),
                );
            if let Some((gp, mk)) = top_leak {
                let on_practice = callbacks.on_practice_mistake.clone();
                cta_row = cta_row.child(
                    ActionButton::new("study-overview-practice-top-leak")
                        .icon(ActionIconName::Play)
                        .label(I18n::format(
                            locale,
                            "study-overview",
                            "practiceTopLeak",
                            &[(
                                "group",
                                Param::from(format!(
                                    "{} · {}",
                                    game_plan_label(locale, gp),
                                    mistake_kind_label(locale, mk)
                                )),
                            )],
                        ))
                        .palette(palette)
                        .on_click(move |_, window, cx| on_practice(gp, mk, window, cx)),
                );
            }
            next_card = next_card
                .child(
                    div()
                        .text_body()
                        .text_color(palette.muted)
                        .child(I18n::format(
                            locale,
                            "study-overview",
                            "deck",
                            &[("name", Param::from(deck_name.as_str()))],
                        )),
                )
                .child(cta_row.children(extra.take()));
        }
        RecommendedStudyAction::Mistake {
            game_plan,
            mistake_kind,
            match_count,
            decision_count,
            loss_per_100,
        } => {
            let on_practice = callbacks.on_practice_mistake.clone();
            let group_title = format!(
                "{} · {}",
                game_plan_label(locale, game_plan),
                mistake_kind_label(locale, mistake_kind)
            );
            next_card = next_card
                .child(
                    div()
                        .text_subject()
                        .text_color(palette.text)
                        .child(group_title),
                )
                .child(div().text_meta().text_color(palette.muted).child(format!(
                    "{} · {}",
                    I18n::format(
                        locale,
                        "study-overview",
                        "groupMatches",
                        &[("count", Param::from(match_count as i64))],
                    ),
                    I18n::format(
                        locale,
                        "study-overview",
                        "groupLoss",
                        &[
                            (
                                "loss",
                                Param::from(format_decimal(locale, loss_per_100, 2, 2)),
                            ),
                            ("count", Param::from(decision_count as i64)),
                        ],
                    ),
                )))
                .child(
                    div().h_flex().gap(px(8.0)).child(
                        ActionButton::new("study-overview-practice-recommended")
                            .icon(ActionIconName::Play)
                            .label(I18n::t(locale, "study-overview", "practiceGroup"))
                            .primary()
                            .palette(palette)
                            .on_click(move |_, window, cx| {
                                on_practice(game_plan, mistake_kind, window, cx)
                            }),
                    ),
                );
        }
        RecommendedStudyAction::ChoosePlayer => {
            next_card =
                next_card.child(div().text_body().text_color(palette.muted).child(I18n::t(
                    locale,
                    "recurring-mistakes",
                    "chooseHelp",
                )));
        }
        RecommendedStudyAction::Loading => {
            next_card =
                next_card.child(div().text_body().text_color(palette.muted).child(I18n::t(
                    locale,
                    "study-overview",
                    "loading",
                )));
        }
        RecommendedStudyAction::Unavailable => {
            next_card = next_card.child(
                div()
                    .text_body()
                    .text_color(palette.warning_text)
                    .child(I18n::t(locale, "study-overview", "unavailable")),
            );
        }
        RecommendedStudyAction::OpenCards => {
            let on_open_cards = callbacks.on_open_flashcards.clone();
            next_card = next_card
                .child(div().text_body().text_color(palette.muted).child(I18n::t(
                    locale,
                    "study-overview",
                    "emptyCards",
                )))
                .child(
                    div().h_flex().gap(px(8.0)).child(
                        ActionButton::new("study-overview-open-cards")
                            .icon(ActionIconName::Cards)
                            .label(I18n::t(locale, "study-overview", "openCards"))
                            .palette(palette)
                            .on_click(move |_, window, cx| on_open_cards(window, cx)),
                    ),
                );
        }
    }

    next_card = next_card.children(extra);

    // ── Section 2: Today's Due/New Breakdown & Editable new_cards_per_day ───
    let mut cards_card = div()
        .id("study-overview-due-card")
        .test_support()
        .v_flex()
        .gap(px(10.0))
        .p(px(16.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .flex_1()
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .child(div().text_panel().text_color(palette.text).child(I18n::t(
                    locale,
                    "study-overview",
                    "dueCards",
                )))
                .child({
                    let on_open_cards = callbacks.on_open_flashcards.clone();
                    ActionButton::new("study-overview-cards-link")
                        .label(I18n::t(locale, "study-overview", "openCards"))
                        .variant(ActionButtonVariant::Ghost)
                        .palette(palette)
                        .on_click(move |_, window, cx| on_open_cards(window, cx))
                }),
        );

    if let Some(err) = &state.summary_error {
        cards_card = cards_card.child(
            StatusBanner::new("study-overview-summary-err", BannerKind::Error, err.clone())
                .palette(palette),
        );
    } else if let Some(summary) = &state.summary {
        let waiting = (summary.new_count - summary.new_available_today).max(0);
        cards_card = cards_card
            .child(
                div()
                    .h_flex()
                    .items_baseline()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_page()
                            .tabular_nums()
                            .text_color(palette.text)
                            .child(format_int(locale, summary.today_count)),
                    )
                    .child(
                        div()
                            .text_body()
                            .tabular_nums()
                            .text_color(palette.muted)
                            .child(I18n::format(
                                locale,
                                "study-overview",
                                "todayBreakdown",
                                &[
                                    (
                                        "due",
                                        Param::from(format_int(locale, summary.review_due_count)),
                                    ),
                                    (
                                        "fresh",
                                        Param::from(format_int(
                                            locale,
                                            summary.new_available_today,
                                        )),
                                    ),
                                ],
                            )),
                    ),
            )
            .when(waiting > 0, |this| {
                this.child(
                    div()
                        .text_meta()
                        .text_color(palette.muted)
                        .child(I18n::format(
                            locale,
                            "study-overview",
                            "newWaiting",
                            &[("count", Param::from(waiting))],
                        )),
                )
            })
            .when(summary.today_count == 0, |this| {
                let note = match summary.next_due_at {
                    Some(dt) => I18n::format(
                        locale,
                        "study-overview",
                        "nextDue",
                        &[(
                            "date",
                            Param::from(format_datetime_medium_local(locale, dt)),
                        )],
                    ),
                    None if summary.card_count == 0 => {
                        I18n::t(locale, "study-overview", "emptyCards").to_string()
                    }
                    None => I18n::t(locale, "study-overview", "noDue").to_string(),
                };
                this.child(div().text_meta().text_color(palette.muted).child(note))
            })
            .child(render_fsrs_retention_strip(
                summary,
                state.horizon,
                &callbacks,
                palette,
                locale,
                cx,
            ));
    } else {
        cards_card = cards_card.child(
            div()
                .text_body()
                .text_color(palette.muted)
                .child(format_due_count(locale, 0)),
        );
    }

    let draft_limit = state.draft_new_cards_per_day(cx);
    let save_enabled =
        !state.saving_preferences && draft_limit.is_some_and(|v| v != state.new_cards_per_day);
    let save_cb = callbacks.on_save_new_cards_per_day.clone();
    let input_for_save = state.new_cards_input.clone();

    cards_card = cards_card.child(
        div()
            .v_flex()
            .gap(px(4.0))
            .pt(px(8.0))
            .border_t_1()
            .border_color(palette.border)
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().text_label().text_color(palette.muted).child(format!(
                        "{} (0–{MAX_NEW_CARDS_PER_DAY})",
                        I18n::t(locale, "study-overview", "newPerDay")
                    )))
                    .child(
                        div().w(px(76.0)).tabular_nums().child(
                            Input::new(&state.new_cards_input).id("study-new-cards-per-day"),
                        ),
                    )
                    .child(
                        ActionButton::new("study-save-new-cards-per-day")
                            .icon(ActionIconName::Save)
                            .label(I18n::t(locale, "study-overview", "saveLimit"))
                            .disabled(!save_enabled)
                            .palette(palette)
                            .on_click(move |_, window, cx| {
                                let raw = input_for_save.read(cx).value();
                                if let Some(val) = parse_and_clamp_new_cards_per_day(raw.as_ref()) {
                                    save_cb(val, window, cx);
                                }
                            }),
                    ),
            )
            .child(div().text_micro().text_color(palette.muted).child(I18n::t(
                locale,
                "study-overview",
                "newPerDayHint",
            )))
            .when_some(state.preferences_notice.clone(), |this, notice| {
                this.child(
                    div()
                        .text_meta()
                        .text_color(palette.success_text)
                        .child(notice),
                )
            }),
    );

    // ── Section 3: Top-3 Recurring Mistake Groups + Player & Independent Filter
    let mut mistakes_card = div()
        .id("study-overview-mistakes-card")
        .test_support()
        .v_flex()
        .gap(px(10.0))
        .p(px(16.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .flex_1()
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_panel()
                        .text_color(palette.text)
                        .child(I18n::t(locale, "study", "mistakes")),
                )
                .child({
                    let on_open_mistakes = callbacks.on_open_mistakes.clone();
                    ActionButton::new("study-overview-open-mistakes")
                        .label(I18n::t(locale, "study-overview", "openMistakes"))
                        .variant(ActionButtonVariant::Ghost)
                        .palette(palette)
                        .on_click(move |_, window, cx| on_open_mistakes(window, cx))
                }),
        )
        .child(player_picker)
        .child(independent_only_checkbox(
            "study-overview-independent-toggle",
            independent_only,
            locale,
            callbacks.on_set_independent,
        ));

    if let Some(err) = &state.mistakes_error {
        mistakes_card = mistakes_card.child(
            StatusBanner::new(
                "study-overview-mistakes-err",
                BannerKind::Error,
                err.clone(),
            )
            .palette(palette),
        );
    } else if selected_player.trim().is_empty() {
        mistakes_card =
            mistakes_card.child(div().text_body().text_color(palette.muted).child(I18n::t(
                locale,
                "recurring-mistakes",
                "chooseHelp",
            )));
    } else if let Some(data) = &state.mistakes {
        let coverage = I18n::format(
            locale,
            "study-overview",
            "coverage",
            &[
                ("decisions", Param::from(data.analyzed_decisions as i64)),
                ("matches", Param::from(data.analyzed_matches as i64)),
            ],
        );
        mistakes_card = mistakes_card.child(
            div()
                .id("study-overview-player-coverage")
                .test_support()
                .role(gpui_kit::Role::Label)
                .aria_value(coverage.clone())
                .text_meta()
                .text_color(palette.muted)
                .child(coverage),
        );
        if data.unanalyzed_matches > 0 {
            mistakes_card =
                mistakes_card.child(div().text_meta().text_color(palette.warning_text).child(
                    I18n::format(
                        locale,
                        "study-overview",
                        "unanalyzed",
                        &[
                            ("missing", Param::from(data.unanalyzed_matches as i64)),
                            ("total", Param::from(data.player_matches as i64)),
                        ],
                    ),
                ));
        }

        if top_three.is_empty() {
            mistakes_card =
                mistakes_card.child(div().text_body().text_color(palette.muted).child(I18n::t(
                    locale,
                    "study-overview",
                    "noRecurring",
                )));
        } else {
            let peak = top_three
                .iter()
                .map(|g| g.total_loss)
                .fold(f64::EPSILON, f64::max);
            for (idx, group) in top_three.iter().enumerate() {
                let gp = group.game_plan;
                let mk = group.mistake_kind;
                let on_practice = callbacks.on_practice_mistake.clone();
                let loss_info = match &group.rates {
                    Some(rates) if !rates.small_sample => I18n::format(
                        locale,
                        "study-overview",
                        "groupLoss",
                        &[
                            (
                                "loss",
                                Param::from(format_decimal(locale, rates.loss_per_100, 2, 2)),
                            ),
                            ("count", Param::from(rates.decision_count as i64)),
                        ],
                    ),
                    _ => format!(
                        "{} · {}",
                        I18n::t(locale, "recurring-mistakes", "smallSample"),
                        format_decimal(locale, group.total_loss, 3, 3)
                    ),
                };

                mistakes_card = mistakes_card.child(
                    div()
                        .id(SharedString::from(format!(
                            "study-overview-top-group-{idx}"
                        )))
                        .test_support()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface_alt)
                        .child(
                            div()
                                .v_flex()
                                .gap(px(2.0))
                                .flex_1()
                                .min_w(px(0.0))
                                .child(
                                    div()
                                        .text_body()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(palette.text)
                                        .child(format!(
                                            "{} · {}",
                                            game_plan_label(locale, gp),
                                            mistake_kind_label(locale, mk)
                                        )),
                                )
                                .child({
                                    let tip = I18n::format(
                                        locale,
                                        "study",
                                        "groupImpact",
                                        &[(
                                            "value",
                                            Param::from(format_decimal(
                                                locale,
                                                group.total_loss,
                                                3,
                                                3,
                                            )),
                                        )],
                                    );
                                    div()
                                        .id(SharedString::from(format!("impact-{idx}")))
                                        .w(px(150.0))
                                        .h(px(4.0))
                                        .bg(palette.border)
                                        .tooltip(move |w, cx| {
                                            Tooltip::new(tip.clone()).build(w, cx)
                                        })
                                        .child(
                                            div()
                                                .w(px(150.0 * (group.total_loss / peak) as f32))
                                                .h_full()
                                                .bg(palette.accent),
                                        )
                                })
                                .child(
                                    div()
                                        .text_meta()
                                        .tabular_nums()
                                        .text_color(palette.muted)
                                        .child(format!(
                                            "{} · {loss_info}",
                                            I18n::format(
                                                locale,
                                                "study-overview",
                                                "groupMatches",
                                                &[("count", Param::from(group.match_count as i64))],
                                            ),
                                        )),
                                ),
                        )
                        .child(
                            ActionButton::new(SharedString::from(format!(
                                "study-overview-practice-top-{idx}"
                            )))
                            .icon(ActionIconName::Play)
                            .label(I18n::t(locale, "recurring-mistakes", "practice"))
                            .palette(palette)
                            .on_click(move |_, window, cx| on_practice(gp, mk, window, cx)),
                        ),
                );
            }
        }
    }

    let recent_strip = render_recent_activity_strip(
        &state.recent_reports,
        &state.recent_practice_days,
        palette,
        locale,
        callbacks.on_open_report,
        callbacks.on_open_reports_tab,
        callbacks.on_open_history_tab,
    );

    div()
        .id("study-overview-panel")
        .test_support()
        .v_flex()
        .gap(px(14.0))
        .w_full()
        .child(next_card)
        .child(
            div()
                .h_flex()
                .items_stretch()
                .gap(px(14.0))
                .w_full()
                .child(cards_card)
                .child(mistakes_card),
        )
        .when_some(recent_strip, |this, strip| this.child(strip))
}

fn activity_calendar(
    activity: &neondojo::learning::ReviewActivity,
    palette: NeonPalette,
    locale: neondojo_i18n::Locale,
) -> impl IntoElement + use<> {
    let today = chrono::Local::now().date_naive();
    let peak = activity
        .ratings
        .iter()
        .copied()
        .max()
        .unwrap_or_default()
        .max(1) as f32;
    let mut calendar = div().h_flex().gap(px(4.0)).items_center();
    for (week, days) in activity.ratings.as_chunks::<7>().0.iter().enumerate() {
        let mut group = div().h_flex().gap(px(2.0)).flex_1();
        for (day, &n) in days.iter().enumerate() {
            let index = week * 7 + day;
            let date = today - chrono::Duration::days((27 - index) as i64);
            let tip = format!(
                "{} · {}",
                format_naive_date_medium(locale, date),
                format_int(locale, n as i64)
            );
            group = group.child(
                div()
                    .id(SharedString::from(format!("review-day-{index}")))
                    .flex_1()
                    .h(px(13.0))
                    .rounded(px(2.0))
                    .bg(if n == 0 {
                        palette.border
                    } else {
                        palette
                            .accent
                            .opacity(0.25 + 0.75 * (n as f32 / peak).sqrt())
                    })
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx)),
            );
        }
        calendar = calendar.child(group);
    }
    calendar
}

fn decision_goals(
    activity: &neondojo::learning::ReviewActivity,
    callbacks: &OverviewCallbacks,
    palette: NeonPalette,
    locale: neondojo_i18n::Locale,
    cx: &App,
) -> (String, String, impl IntoElement + use<>) {
    let prefs = cx.try_global::<LocalUiState>().map(|s| &s.study);
    let accuracy = prefs.and_then(|p| p.accuracy_goal);
    let loss = prefs.and_then(|p| p.loss_goal_milli);
    let next_acc = match accuracy {
        None => Some(80),
        Some(80) => Some(90),
        Some(90) => Some(95),
        _ => None,
    };
    let next_loss = match loss {
        None => Some(80),
        Some(80) => Some(40),
        Some(40) => Some(20),
        _ => None,
    };
    let set_acc = callbacks.on_goal.clone();
    let set_loss = callbacks.on_goal.clone();
    let off = || I18n::t(locale, "study", "offGoal").to_string();
    let score =
        (activity.checked_7d > 0).then(|| activity.correct_7d as f64 / activity.checked_7d as f64);
    let mark = |met: Option<bool>| match met {
        Some(true) => " ✓",
        Some(false) => " ↓",
        None => "",
    };
    let score_text = score
        .map(|v| {
            format!(
                "{} · {}/{}{}",
                format_percent(locale, v, 0),
                activity.correct_7d,
                activity.checked_7d,
                mark(accuracy.map(|goal| v >= goal as f64 / 100.0))
            )
        })
        .unwrap_or_else(|| "—".into());
    let loss_text = activity
        .mean_loss_7d
        .map(|v| {
            format!(
                "{}{}",
                format_decimal(locale, v, 3, 3),
                mark(loss.map(|goal| v <= goal as f64 / 1000.0))
            )
        })
        .unwrap_or_else(|| "—".into());
    let goals = div()
        .h_flex()
        .flex_wrap()
        .gap(px(6.0))
        .child(
            ActionButton::new("study-accuracy-goal")
                .tab_stop()
                .palette(palette)
                .label(format!(
                    "{} · {}",
                    I18n::t(locale, "study", "accuracyGoal"),
                    accuracy
                        .map(|n| format_percent(locale, n as f64 / 100.0, 0))
                        .unwrap_or_else(off)
                ))
                .on_click(move |_, w, cx| set_acc(next_acc, loss, w, cx)),
        )
        .child(
            ActionButton::new("study-loss-goal")
                .tab_stop()
                .palette(palette)
                .label(format!(
                    "{} · {}",
                    I18n::t(locale, "study", "lossGoal"),
                    loss.map(|n| format_decimal(locale, n as f64 / 1000.0, 3, 3))
                        .unwrap_or_else(off)
                ))
                .on_click(move |_, w, cx| set_loss(accuracy, next_loss, w, cx)),
        );

    (score_text, loss_text, goals)
}

fn render_fsrs_retention_strip(
    summary: &LearningSummary,
    horizon: usize,
    callbacks: &OverviewCallbacks,
    palette: NeonPalette,
    locale: neondojo_i18n::Locale,
    cx: &App,
) -> impl IntoElement + use<> {
    let retention_txt = summary
        .retention_7d
        .map(|r| format_percent(locale, r, 0))
        .unwrap_or_else(|| "—".to_string());
    let streak_txt = I18n::format(
        locale,
        "study-overview",
        "streakDays",
        &[("count", Param::from(summary.streak_days as i64))],
    );
    let activity = &summary.activity;
    let upcoming = &activity.upcoming[..horizon];
    let max_bar = upcoming.iter().copied().max().unwrap_or(0).max(1) as f32;

    // Keep an empty forecast compact and let the tallest bar plus its label set the row height.
    let mut forecast_bars = div()
        .h_flex()
        .items_end()
        .gap(px(4.0))
        .min_h(px(34.0))
        .flex_shrink_0();
    for (idx, &count) in upcoming.iter().enumerate() {
        let bar_h = if count == 0 {
            3.0
        } else {
            ((count as f32 / max_bar) * 28.0).clamp(5.0, 28.0)
        };
        let day_label = if horizon > 7 && idx > 0 && idx % 7 != 0 {
            String::new()
        } else if idx == 0 {
            I18n::t(locale, "study-overview", "todayShort").to_string()
        } else {
            format!("+{idx}d")
        };
        let date = chrono::Local::now().date_naive() + chrono::Duration::days(idx as i64);
        let tip = format!(
            "{} · {}",
            format_naive_date_medium(locale, date),
            format_int(locale, count as i64)
        );
        forecast_bars =
            forecast_bars.child(
                div()
                    .id(SharedString::from(format!("study-overview-forecast-{idx}")))
                    .test_support()
                    .v_flex()
                    .items_center()
                    .justify_end()
                    .gap(px(2.0))
                    .flex_1()
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                    .child(div().w_full().h(px(bar_h)).rounded(px(2.0)).bg(
                        if idx == 0 && count > 0 {
                            palette.accent
                        } else if count > 0 {
                            palette.control_border
                        } else {
                            palette.border
                        },
                    ))
                    .child(
                        div()
                            .text_micro()
                            .tabular_nums()
                            .text_color(palette.muted)
                            .h(px(14.0))
                            .child(day_label),
                    ),
            );
    }

    let count = upcoming.iter().sum::<u64>();
    let mut horizons = div().h_flex().flex_wrap().gap(px(4.0));
    for n in [7, 14, 30] {
        let set = callbacks.on_horizon.clone();
        horizons = horizons.child(
            ActionButton::new(SharedString::from(format!("forecast-{n}")))
                .tab_stop()
                .palette(palette)
                .variant(if n == horizon {
                    ActionButtonVariant::Primary
                } else {
                    ActionButtonVariant::Ghost
                })
                .label(I18n::format(
                    locale,
                    "study",
                    "forecastDays",
                    &[("count", Param::from(n as i64))],
                ))
                .on_click(move |_, window, cx| set(n, window, cx)),
        );
    }
    let calendar = activity_calendar(activity, palette, locale);
    let (score_text, loss_text, goals) = decision_goals(activity, callbacks, palette, locale, cx);

    div()
        .id("study-overview-retention-strip")
        .test_support()
        .v_flex()
        .gap(px(8.0))
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(palette.surface_alt)
        .border_1()
        .border_color(palette.border)
        .child(
            div()
                .h_flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(retention_kpi(
                    I18n::t(locale, "study-overview", "reviewsToday"),
                    format_int(locale, summary.reviews_today as i64),
                    palette,
                ))
                .child(retention_kpi(
                    I18n::t(locale, "study-overview", "retention7d"),
                    retention_txt,
                    palette,
                ))
                .child(retention_kpi(
                    I18n::t(locale, "study", "accuracy7d"),
                    score_text,
                    palette,
                ))
                .child(retention_kpi(
                    I18n::t(locale, "study", "loss7d"),
                    loss_text,
                    palette,
                ))
                .child(retention_kpi(
                    I18n::t(locale, "study-overview", "streak"),
                    streak_txt,
                    palette,
                )),
        )
        .child(
            div()
                .v_flex()
                .gap(px(4.0))
                .child(goals)
                .child(div().text_micro().text_color(palette.muted).child(I18n::t(
                    locale,
                    "study",
                    "activity28",
                )))
                .child(calendar)
                .child(horizons)
                .child(
                    div()
                        .id("study-overview-forecast-count")
                        .test_support()
                        .text_meta()
                        .text_color(palette.muted)
                        .child(I18n::format(
                            locale,
                            "study",
                            "forecastCount",
                            &[
                                ("count", Param::from(count as i64)),
                                ("minutes", Param::from(count.div_ceil(2) as i64)),
                            ],
                        )),
                )
                .child(forecast_bars),
        )
}

fn retention_kpi(label: &str, value: String, palette: NeonPalette) -> impl IntoElement {
    div()
        .v_flex()
        .gap(px(1.0))
        .child(
            div()
                .text_micro()
                .text_color(palette.muted)
                .child(label.to_string()),
        )
        .child(
            div()
                .text_body()
                .font_weight(FontWeight::SEMIBOLD)
                .tabular_nums()
                .text_color(palette.text)
                .child(value),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_recent_activity_strip(
    recent_reports: &[StudyReportSummary],
    recent_practice: &[MistakePracticeDay],
    palette: NeonPalette,
    locale: neondojo_i18n::Locale,
    on_open_report: UiCallback<Uuid>,
    on_open_reports_tab: UiAction,
    on_open_history_tab: UiAction,
) -> Option<impl IntoElement> {
    if recent_reports.is_empty() && recent_practice.is_empty() {
        return None;
    }
    let mut reports_box = div()
        .id("study-overview-recent-reports")
        .test_support()
        .v_flex()
        .gap(px(6.0))
        .flex_1()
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
                .child(div().text_panel().text_color(palette.text).child(I18n::t(
                    locale,
                    "study-overview",
                    "recentReports",
                )))
                .child(
                    ActionButton::new("study-overview-all-reports")
                        .label(I18n::t(locale, "study", "reports"))
                        .variant(ActionButtonVariant::Ghost)
                        .palette(palette)
                        .on_click(move |_, window, cx| on_open_reports_tab(window, cx)),
                ),
        );
    if recent_reports.is_empty() {
        reports_box = reports_box.child(
            div()
                .text_meta()
                .text_color(palette.muted)
                .child(I18n::t(locale, "study", "empty")),
        );
    } else {
        for (idx, rep) in recent_reports.iter().take(3).enumerate() {
            let rid = rep.id;
            let on_open = on_open_report.clone();
            let hover_bg = palette.surface_alt;
            let pr_txt = rep
                .first_attempt_rating
                .map(|v| format_pr(locale, v))
                .unwrap_or_else(|| "—".to_string());
            reports_box = reports_box.child(
                div()
                    .id(SharedString::from(format!("study-overview-report-{idx}")))
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .bg(palette.surface_alt)
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(move |_, window, cx| on_open(rid, window, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .truncate()
                            .text_table()
                            .text_color(palette.text)
                            .child(format!(
                                "{} · {}",
                                rep.name,
                                format_datetime_short_local(locale, rep.updated_at)
                            )),
                    )
                    .child(
                        div()
                            .text_meta()
                            .tabular_nums()
                            .text_color(palette.muted)
                            .child(pr_txt),
                    ),
            );
        }
    }

    let mut practice_box = div()
        .id("study-overview-recent-practice")
        .test_support()
        .v_flex()
        .gap(px(6.0))
        .flex_1()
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
                .child(div().text_panel().text_color(palette.text).child(I18n::t(
                    locale,
                    "study-overview",
                    "recentPractice",
                )))
                .child(
                    ActionButton::new("study-overview-all-history")
                        .label(I18n::t(locale, "position-browser", "practiceHistory"))
                        .variant(ActionButtonVariant::Ghost)
                        .palette(palette)
                        .on_click(move |_, window, cx| on_open_history_tab(window, cx)),
                ),
        );
    if recent_practice.is_empty() {
        practice_box =
            practice_box.child(div().text_meta().text_color(palette.muted).child(I18n::t(
                locale,
                "position-browser",
                "practiceHistoryEmpty",
            )));
    } else {
        for (idx, day) in recent_practice.iter().take(3).enumerate() {
            let plan = game_plan_from_str(&day.game_plan)
                .map(|p| game_plan_label(locale, p))
                .unwrap_or(&day.game_plan);
            let kind = mistake_kind_from_str(&day.mistake_kind)
                .map(|k| mistake_kind_label(locale, k))
                .unwrap_or(&day.mistake_kind);
            let acc = if day.attempts > 0 {
                day.best as f64 / day.attempts as f64
            } else {
                0.0
            };
            practice_box = practice_box.child(
                div()
                    .id(SharedString::from(format!("study-overview-practice-{idx}")))
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(6.0))
                    .bg(palette.surface_alt)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .truncate()
                            .text_table()
                            .text_color(palette.text)
                            .child(format!(
                                "{} · {plan} · {kind}",
                                format_naive_date_medium(locale, day.day)
                            )),
                    )
                    .child(
                        div()
                            .text_meta()
                            .tabular_nums()
                            .text_color(palette.muted)
                            .child(format!(
                                "{} · {}",
                                format_percent(locale, acc, 0),
                                format_decimal(locale, day.average_equity_loss, 3, 3)
                            )),
                    ),
            );
        }
    }

    Some(
        div()
            .h_flex()
            .items_stretch()
            .gap(px(14.0))
            .w_full()
            .child(reports_box)
            .child(practice_box),
    )
}
