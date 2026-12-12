//! Insights tab of a player profile.
//!
//! Compares the player's equity loss with their opponents' in the same
//! matches: by game plan and cube side on a radar, ranked as strengths and
//! weaknesses, by checker theme, by coach's note and by cube tendency. A
//! focused group lists its largest errors on mini boards with a Practice
//! round, and another profile can be overlaid for comparison.

use super::insight_charts::{
    CubeQuadrantConfig, QuadrantPoint, RadarConfig, RadarSeries, cube_quadrant, radar,
};
use super::insight_common::{
    FilterBarOptions, PlayerDetailEvent, StatsFilter, card, category_label, cube_kind_label,
    figure, filter_bar, impact_text, note, note_advice, note_label, rate_text, t, theme_label,
};
use crate::app_context::{DesktopAppContext, themed_board};
use crate::i18n::{current_locale, format_domain_error};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::tokio_bridge::spawn_facade_read;
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::modal::ModalBusyLock;
use crate::ui::searchable_select::searchable_select;
use crate::workspaces::positions::decision_dialogs::DecisionPracticeDialogView;
use crate::workspaces::positions::decision_search::DecisionHitRow;
use crate::workspaces::positions::practice_board::position_to_board_position;
use crate::workspaces::study::common::preview_for_notation;
use gpui_kit::{
    AppContext, Context, Entity, EventEmitter, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Task, TestSupportExt,
    Window, base::StyledExt, component::searchable_list::SearchableListItem, div,
    prelude::FluentBuilder, px,
};
use neondojo::player_insights::{
    CubeErrorCount, CubeTendency, InsightCategory, InsightFocus, InsightPlayer,
    MAX_INSIGHT_DECISIONS, PlayerInsights, Rate,
};
use neondojo::recurring_mistakes::MistakeKind;
use neondojo_board::{BoardView, BoardViewMode};
use neondojo_i18n::{
    I18n, Locale, Param, format_decimal, format_equity, format_int, format_percent,
    localize_decision,
};

/// Errors shown on mini boards.
const MINI_BOARDS: usize = 3;
/// Strengths and weaknesses listed on each side.
const RANKED: usize = 4;
const CUBE_KINDS: [MistakeKind; 4] = [
    MistakeKind::MissedDouble,
    MistakeKind::PrematureDouble,
    MistakeKind::WrongTake,
    MistakeKind::WrongPass,
];

/// A profile to overlay in Insights.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct CompareChoice {
    pub player: InsightPlayer,
    pub name: SharedString,
}

impl SearchableListItem for CompareChoice {
    type Value = InsightPlayer;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn value(&self) -> &InsightPlayer {
        &self.player
    }
}

pub struct PlayerInsightsView {
    player: InsightPlayer,
    filter: StatsFilter,
    insights: Option<PlayerInsights>,
    loading: bool,
    error: Option<SharedString>,
    compare_choices: Vec<CompareChoice>,
    compare: Option<CompareChoice>,
    compare_insights: Option<PlayerInsights>,
    focus: InsightFocus,
    hits: Vec<DecisionHitRow>,
    hits_loading: bool,
    boards: Vec<Entity<BoardView>>,
    _load_task: Option<Task<()>>,
    _compare_task: Option<Task<()>>,
    _hits_task: Option<Task<()>>,
}

impl EventEmitter<PlayerDetailEvent> for PlayerInsightsView {}

/// Widths of the value columns of the group, theme, note and cube rows.
const ROW_WIDTHS: [Option<f32>; 4] = [None, Some(96.0), Some(96.0), Some(76.0)];

impl PlayerInsightsView {
    pub fn new(
        player: InsightPlayer,
        filter: StatsFilter,
        compare_choices: Vec<CompareChoice>,
        cx: &mut Context<Self>,
    ) -> Self {
        let boards = (0..MINI_BOARDS)
            .map(|index| {
                cx.new(|cx| {
                    let mut board = themed_board(
                        ["insight-board-0", "insight-board-1", "insight-board-2"][index],
                        cx,
                    );
                    board.set_show_pip_counts(false, cx);
                    board.set_show_player_bars(false, cx);
                    board
                })
            })
            .collect();
        let mut view = Self {
            player,
            filter,
            insights: None,
            loading: false,
            error: None,
            compare_choices,
            compare: None,
            compare_insights: None,
            focus: InsightFocus::All,
            hits: Vec::new(),
            hits_loading: false,
            boards,
            _load_task: None,
            _compare_task: None,
            _hits_task: None,
        };
        view.load(cx);
        view
    }

    pub fn player(&self) -> InsightPlayer {
        self.player
    }

    pub fn set_compare_choices(&mut self, choices: Vec<CompareChoice>, cx: &mut Context<Self>) {
        if self.compare_choices != choices {
            self.compare_choices = choices;
            cx.notify();
        }
    }

    fn set_filter(&mut self, filter: StatsFilter, cx: &mut Context<Self>) {
        if self.filter == filter {
            return;
        }
        self.filter = filter;
        self.load(cx);
        self.load_compare(cx);
        cx.emit(PlayerDetailEvent::FilterChanged(filter));
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let query = self.filter.query(self.player);
        let locale = current_locale(cx);
        let Some(task) = spawn_facade_read(cx, move |facade| async move {
            facade.get_player_insights(query).await
        }) else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();
        self._load_task = Some(cx.spawn(async move |this, cx| {
            let Ok(result) = task.await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                view.loading = false;
                match result {
                    Ok(insights) => {
                        view.insights = Some(insights);
                        view.load_hits(cx);
                    }
                    Err(error) => view.error = Some(format_domain_error(locale, &error).into()),
                }
                cx.notify();
            });
        }));
    }

    fn set_compare(&mut self, player: Option<InsightPlayer>, cx: &mut Context<Self>) {
        self.compare = player.and_then(|player| {
            self.compare_choices
                .iter()
                .find(|choice| choice.player == player)
                .cloned()
        });
        self.compare_insights = None;
        self.load_compare(cx);
        cx.notify();
    }

    fn load_compare(&mut self, cx: &mut Context<Self>) {
        let Some(compare) = &self.compare else {
            self._compare_task = None;
            return;
        };
        let query = self.filter.query(compare.player);
        let locale = current_locale(cx);
        let Some(task) = spawn_facade_read(cx, move |facade| async move {
            facade.get_player_insights(query).await
        }) else {
            return;
        };
        self._compare_task = Some(cx.spawn(async move |this, cx| {
            let Ok(result) = task.await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(insights) => view.compare_insights = Some(insights),
                    Err(error) => view.error = Some(format_domain_error(locale, &error).into()),
                }
                cx.notify();
            });
        }));
    }

    fn set_focus(&mut self, focus: InsightFocus, cx: &mut Context<Self>) {
        // A second click on the focused group returns to every error.
        self.focus = if self.focus == focus {
            InsightFocus::All
        } else {
            focus
        };
        self.load_hits(cx);
        cx.notify();
    }

    fn load_hits(&mut self, cx: &mut Context<Self>) {
        let query = self.filter.query(self.player);
        let focus = self.focus;
        let locale = current_locale(cx);
        let Some(task) = spawn_facade_read(cx, move |facade| async move {
            facade
                .list_player_insight_decisions(query, focus, MAX_INSIGHT_DECISIONS)
                .await
        }) else {
            return;
        };
        self.hits_loading = true;
        self._hits_task = Some(cx.spawn(async move |this, cx| {
            let Ok(result) = task.await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                view.hits_loading = false;
                match result {
                    Ok(values) => {
                        view.hits = values
                            .into_iter()
                            .filter_map(|value| serde_json::from_value(value).ok())
                            .collect();
                        view.sync_boards(cx);
                    }
                    Err(error) => view.error = Some(format_domain_error(locale, &error).into()),
                }
                cx.notify();
            });
        }));
    }

    fn sync_boards(&mut self, cx: &mut Context<Self>) {
        for (board, hit) in self.boards.iter().zip(&self.hits) {
            let position = position_to_board_position(&hit.position, false);
            let preview = (hit.kind == "checker")
                .then(|| preview_for_notation(&hit.position, &hit.played))
                .flatten();
            let players = hit.players.clone();
            let pending_cube = hit.kind == "cube_response";
            board.update(cx, |board, cx| {
                board.set_position(position, cx);
                board.set_players(players[0].clone(), players[1].clone(), cx);
                board.set_cube_offer_pending(pending_cube, cx);
                board.set_preview(preview, BoardViewMode::Arrows, cx);
            });
        }
    }

    fn practice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let questions: Vec<_> = self
            .hits
            .iter()
            .filter(|hit| hit.practicable)
            .cloned()
            .collect();
        if questions.is_empty() {
            return;
        }
        let facade = cx
            .try_global::<DesktopAppContext>()
            .and_then(DesktopAppContext::facade);
        let busy = ModalBusyLock::new_entity(false, cx);
        let dialog = cx
            .new(|cx| DecisionPracticeDialogView::new(facade, questions, busy.clone(), window, cx));
        DecisionPracticeDialogView::open_modal(dialog, busy, window, cx);
    }

    fn focus_label(&self, locale: Locale) -> String {
        match self.focus {
            InsightFocus::All => t(locale, "allErrors").to_owned(),
            InsightFocus::Category(category) => category_label(locale, category).to_owned(),
            InsightFocus::Theme(theme) => theme_label(locale, theme).to_owned(),
            InsightFocus::Note(note) => note_label(locale, note).to_owned(),
            InsightFocus::Cube(kind) => cube_kind_label(locale, kind).to_owned(),
        }
    }

    fn render_compare_bar(
        &self,
        locale: Locale,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let select = searchable_select(
            "player-insights-compare",
            self.compare_choices.clone(),
            self.compare.as_ref().map(|choice| choice.player),
            |view: &mut Self, player, _, cx| view.set_compare(Some(player), cx),
            window,
            cx,
        )
        .placeholder(t(locale, "compareNone"));
        let entity = cx.entity().downgrade();
        div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .text_label()
                    .text_color(p.muted)
                    .child(t(locale, "compareWith")),
            )
            // The select fills its parent, so the box sets its width.
            .child(div().w(px(260.0)).flex_none().child(select))
            .when(self.compare.is_some(), |this| {
                this.child(
                    ActionButton::new("player-insights-compare-clear")
                        .icon(ActionIconName::Close)
                        .tooltip(t(locale, "compareClear"))
                        .ghost()
                        .dense_nav()
                        .palette(p)
                        .on_click(move |_, _, cx| {
                            let _ = entity.update(cx, |view, cx| view.set_compare(None, cx));
                        }),
                )
            })
            .child(note(t(locale, "compareHint"), p))
    }

    fn render_summary(
        &self,
        insights: &PlayerInsights,
        locale: Locale,
        p: NeonPalette,
    ) -> impl IntoElement {
        let versus = |own: Rate, opponent: Rate| {
            format!(
                "{} · {}",
                rate_text(locale, own.value()),
                rate_text(locale, opponent.value())
            )
        };
        div()
            .h_flex()
            .flex_wrap()
            .gap(px(8.0))
            .child(figure(
                t(locale, "lossRateVersus"),
                versus(insights.own, insights.opponent),
                p.accent,
                p,
            ))
            .child(figure(
                t(locale, "checkerVersus"),
                versus(insights.own_checker, insights.opponent_checker),
                p.text,
                p,
            ))
            .child(figure(
                t(locale, "cubeVersus"),
                versus(insights.own_cube, insights.opponent_cube),
                p.text,
                p,
            ))
            .child(figure(
                t(locale, "winRate"),
                insights
                    .record
                    .win_rate()
                    .map_or_else(|| "—".to_owned(), |rate| format_percent(locale, rate, 0)),
                p.text,
                p,
            ))
            .child(figure(
                t(locale, "netLuck"),
                insights
                    .luck_per_match
                    .map_or_else(|| "—".to_owned(), |luck| format_equity(locale, luck)),
                p.text,
                p,
            ))
            .child(figure(
                t(locale, "analysedMatches"),
                I18n::format(
                    locale,
                    "player-insights",
                    "analysedOf",
                    &[
                        ("analysed", Param::from(insights.analysed_matches as i64)),
                        ("total", Param::from(insights.matches as i64)),
                    ],
                ),
                p.text,
                p,
            ))
    }

    fn render_radar(
        &self,
        insights: &PlayerInsights,
        locale: Locale,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let labels: Vec<String> = insights
            .categories
            .iter()
            .map(|entry| category_label(locale, entry.category).to_owned())
            .collect();
        let own: Vec<_> = insights
            .categories
            .iter()
            .map(|entry| entry.own.value())
            .collect();
        let opponent: Vec<_> = insights
            .categories
            .iter()
            .map(|entry| entry.opponent.value())
            .collect();
        let compare: Option<Vec<_>> = self.compare_insights.as_ref().map(|other| {
            InsightCategory::ALL
                .iter()
                .map(|category| {
                    other
                        .categories
                        .iter()
                        .find(|entry| entry.category == *category)
                        .and_then(|entry| entry.own.value())
                })
                .collect()
        });
        let mut series = vec![
            RadarSeries {
                name: t(locale, "legendOpponents").into(),
                values: opponent,
                color: p.muted,
                filled: false,
            },
            RadarSeries {
                name: t(locale, "legendOwn").into(),
                values: own,
                color: p.accent,
                filled: true,
            },
        ];
        let compare_name = self.compare.as_ref().map(|choice| choice.name.clone());
        if let (Some(values), Some(name)) = (compare, compare_name.clone()) {
            series.push(RadarSeries {
                name,
                values,
                color: p.warning_text,
                filled: false,
            });
        }
        let selected_index = match self.focus {
            InsightFocus::Category(cat) => insights
                .categories
                .iter()
                .position(|entry| entry.category == cat),
            _ => None,
        };
        let categories: Vec<_> = insights.categories.iter().map(|e| e.category).collect();
        let entity = cx.entity().downgrade();
        card(t(locale, "radar"), p)
            .child(note(t(locale, "radarHint"), p))
            .child(
                div()
                    .id("player-insights-radar")
                    .test_support()
                    .role(gpui_kit::Role::Group)
                    .aria_label(t(locale, "radar"))
                    .child(radar(
                        RadarConfig {
                            id: "player-insights-radar-chart".into(),
                            labels,
                            tooltips: Vec::new(),
                            series,
                            capped: true,
                            selected_index,
                            locale,
                            on_select: Some(std::rc::Rc::new(move |idx, _, cx| {
                                if let Some(&category) = categories.get(idx) {
                                    let _ = entity.update(cx, |view, cx| {
                                        view.set_focus(InsightFocus::Category(category), cx);
                                    });
                                }
                            })),
                        },
                        p,
                        window,
                        cx,
                    )),
            )
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap(px(14.0))
                    .child(legend(t(locale, "legendOwn").into(), p.accent, p))
                    .child(legend(t(locale, "legendOpponents").into(), p.muted, p))
                    .when_some(compare_name, |this, name| {
                        this.child(legend(name, p.warning_text, p))
                    }),
            )
    }

    fn focus_row(
        &self,
        id: SharedString,
        focus: InsightFocus,
        cells: Vec<(String, Hsla)>,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity().downgrade();
        let selected = self.focus == focus;
        let widths = ROW_WIDTHS;
        gpui_kit::base::Button::new(id)
            .aria_selected(selected)
            .h_flex()
            .items_center()
            .gap(px(8.0))
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(4.0))
            .cursor_pointer()
            .when(selected, |this| this.bg(p.selected))
            .hover(move |style| style.bg(p.surface_alt))
            .on_click(move |_, _, cx| {
                let _ = entity.update(cx, |view, cx| view.set_focus(focus, cx));
            })
            .children(cells.into_iter().enumerate().map(|(index, (text, color))| {
                let cell = div().text_label().tabular_nums().text_color(color);
                match widths.get(index).copied().flatten() {
                    Some(width) => cell.w(px(width)).flex_none().text_right(),
                    None => cell.flex_1().min_w(px(0.0)).truncate(),
                }
                .child(text)
            }))
    }

    fn header_row(labels: [&'static str; 4], p: NeonPalette) -> impl IntoElement {
        let widths = ROW_WIDTHS;
        div()
            .h_flex()
            .gap(px(8.0))
            .px(px(8.0))
            .children(labels.into_iter().zip(widths).map(|(label, width)| {
                let cell = div().text_micro().text_color(p.muted);
                match width {
                    Some(width) => cell.w(px(width)).flex_none().text_right(),
                    None => cell.flex_1(),
                }
                .child(label)
            }))
    }

    fn impact_color(impact: Option<f64>, p: NeonPalette) -> Hsla {
        match impact {
            Some(value) if value > 0.005 => p.bad_text,
            Some(value) if value < -0.005 => p.success_text,
            _ => p.muted,
        }
    }

    fn render_ranking(
        &self,
        insights: &PlayerInsights,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let mut ranked: Vec<_> = insights
            .categories
            .iter()
            .filter_map(|entry| entry.impact.map(|impact| (entry, impact)))
            .collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        let weaknesses: Vec<_> = ranked
            .iter()
            .filter(|(_, impact)| *impact > 0.0)
            .take(RANKED)
            .collect();
        let strengths: Vec<_> = ranked
            .iter()
            .rev()
            .filter(|(_, impact)| *impact < 0.0)
            .take(RANKED)
            .collect();
        let headers = [
            t(locale, "group"),
            t(locale, "ownRate"),
            t(locale, "theirRate"),
            t(locale, "impact"),
        ];
        let column = |title: &'static str,
                      entries: Vec<&(&neondojo::player_insights::CategoryInsight, f64)>,
                      color: Hsla| {
            let mut list = div()
                .v_flex()
                .flex_1()
                .min_w(px(280.0))
                .gap(px(2.0))
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color)
                        .child(title),
                )
                .child(Self::header_row(headers, p));
            if entries.is_empty() {
                list = list.child(note(t(locale, "noneYet"), p));
            }
            for (entry, impact) in entries {
                list = list.child(self.focus_row(
                    SharedString::from(format!("insight-category-{:?}", entry.category)),
                    InsightFocus::Category(entry.category),
                    vec![
                        (category_label(locale, entry.category).to_owned(), p.text),
                        (rate_text(locale, entry.own.value()), p.accent),
                        (rate_text(locale, entry.opponent.value()), p.muted),
                        (
                            impact_text(locale, Some(*impact)),
                            Self::impact_color(Some(*impact), p),
                        ),
                    ],
                    p,
                    cx,
                ));
            }
            list
        };
        card(t(locale, "strengthsWeaknesses"), p)
            .child(note(t(locale, "impactHint"), p))
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(16.0))
                    .child(column(t(locale, "weaknesses"), weaknesses, p.bad_text))
                    .child(column(t(locale, "strengths"), strengths, p.success_text)),
            )
    }

    fn render_focus(&self, locale: Locale, p: NeonPalette, cx: &Context<Self>) -> impl IntoElement {
        let practicable = self.hits.iter().filter(|hit| hit.practicable).count();
        let entity = cx.entity().downgrade();
        let title = I18n::format(
            locale,
            "player-insights",
            "biggestMistakes",
            &[("group", Param::from(self.focus_label(locale)))],
        );
        let boards = self
            .hits
            .iter()
            .zip(&self.boards)
            .enumerate()
            .map(|(index, (hit, board))| {
                let event = hit.to_open_analysis_event();
                let entity = entity.clone();
                div()
                    .v_flex()
                    .gap(px(4.0))
                    .w(px(260.0))
                    .child(div().w(px(260.0)).h(px(180.0)).child(board.clone()))
                    .child(
                        div()
                            .text_meta()
                            .tabular_nums()
                            .text_color(p.bad_text)
                            .child(format!(
                                "{}: {}",
                                t(locale, "loss"),
                                format_decimal(locale, hit.equity_loss, 3, 3)
                            )),
                    )
                    .child(div().text_meta().text_color(p.text).child(format!(
                        "{}: {}",
                        I18n::t(locale, "recurring-mistakes", "played"),
                        localize_decision(locale, &hit.played)
                    )))
                    .child(div().text_meta().text_color(p.success_text).child(format!(
                        "{}: {}",
                        I18n::t(locale, "recurring-mistakes", "best"),
                        localize_decision(locale, &hit.best)
                    )))
                    .when_some(event, |this, event| {
                        this.child(
                            ActionButton::new(SharedString::from(format!(
                                "player-insights-open-{index}"
                            )))
                            .icon(ActionIconName::Analysis)
                            .label(I18n::t(locale, "player-directory", "openMatch"))
                            .ghost()
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                let event = event.clone();
                                let _ = entity.update(cx, |_, cx| {
                                    cx.emit(PlayerDetailEvent::Workspace(Box::new(event)));
                                });
                            }),
                        )
                    })
            });
        let practice_entity = cx.entity().downgrade();
        card(title, p)
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(note(t(locale, "focusHint"), p))
                    .when(practicable > 0, |this| {
                        this.child(
                            ActionButton::new("player-insights-practice")
                                .icon(ActionIconName::Cards)
                                .label(I18n::format(
                                    locale,
                                    "player-insights",
                                    "practice",
                                    &[("count", Param::from(practicable as i64))],
                                ))
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    let _ = practice_entity
                                        .update(cx, |view, cx| view.practice(window, cx));
                                }),
                        )
                    }),
            )
            .when(self.hits.is_empty() && !self.hits_loading, |this| {
                this.child(note(t(locale, "noErrors"), p))
            })
            .child(
                div()
                    .id("player-insights-mini-boards")
                    .test_support()
                    .h_flex()
                    .flex_wrap()
                    .gap(px(14.0))
                    .children(boards),
            )
    }

    fn render_themes(
        &self,
        insights: &PlayerInsights,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let per_hundred = |rate: Rate, base: Rate| {
            (base.decisions > 0).then(|| 100.0 * rate.decisions as f64 / base.decisions as f64)
        };
        let count = |value: Option<f64>| {
            value.map_or_else(
                || "—".to_owned(),
                |value| format_decimal(locale, value, 1, 1),
            )
        };
        let mut list = card(t(locale, "themes"), p)
            .child(note(t(locale, "themesHint"), p))
            .child(Self::header_row(
                [
                    t(locale, "theme"),
                    t(locale, "ownPer100"),
                    t(locale, "theirPer100"),
                    t(locale, "impact"),
                ],
                p,
            ));
        for entry in &insights.themes {
            if entry.own.decisions == 0 && entry.opponent.decisions == 0 {
                continue;
            }
            list = list.child(self.focus_row(
                SharedString::from(format!("insight-theme-{}", entry.theme.label())),
                InsightFocus::Theme(entry.theme),
                vec![
                    (theme_label(locale, entry.theme).to_owned(), p.text),
                    (
                        count(per_hundred(entry.own, insights.own_checker)),
                        p.accent,
                    ),
                    (
                        count(per_hundred(entry.opponent, insights.opponent_checker)),
                        p.muted,
                    ),
                    (
                        impact_text(locale, entry.impact),
                        Self::impact_color(entry.impact, p),
                    ),
                ],
                p,
                cx,
            ));
        }
        list
    }

    fn render_notes(
        &self,
        insights: &PlayerInsights,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let mut notes: Vec<_> = insights
            .notes
            .iter()
            .filter(|entry| entry.own.decisions > 0)
            .collect();
        notes.sort_by(|a, b| {
            b.impact
                .unwrap_or(f64::MIN)
                .total_cmp(&a.impact.unwrap_or(f64::MIN))
        });
        let mut list = card(t(locale, "coachNotes"), p).child(note(t(locale, "coachNotesHint"), p));
        if notes.is_empty() {
            return list.child(note(t(locale, "noneYet"), p));
        }
        list = list.child(Self::header_row(
            [
                t(locale, "note"),
                t(locale, "ownErrors"),
                t(locale, "theirErrors"),
                t(locale, "impact"),
            ],
            p,
        ));
        for entry in notes {
            list = list
                .child(self.focus_row(
                    SharedString::from(format!("insight-note-{}", entry.note.bit())),
                    InsightFocus::Note(entry.note),
                    vec![
                        (note_label(locale, entry.note).to_owned(), p.text),
                        (format_int(locale, entry.own.decisions as i64), p.accent),
                        (format_int(locale, entry.opponent.decisions as i64), p.muted),
                        (
                            impact_text(locale, entry.impact),
                            Self::impact_color(entry.impact, p),
                        ),
                    ],
                    p,
                    cx,
                ))
                .child(
                    div()
                        .px(px(8.0))
                        .pb(px(4.0))
                        .text_meta()
                        .text_color(p.muted)
                        .child(note_advice(locale, entry.note)),
                );
        }
        list
    }

    fn render_cube(
        &self,
        insights: &PlayerInsights,
        locale: Locale,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let point = |tendency: &CubeTendency, color: Hsla, label: String| {
            let doubling = tendency.doubling();
            let taking = tendency.taking();
            (doubling.is_some() || taking.is_some()).then_some(QuadrantPoint {
                doubling,
                taking,
                color,
                label,
                tooltip: None,
            })
        };
        let mut points: Vec<_> = [
            point(
                &insights.opponent_cube_tendency,
                p.muted,
                t(locale, "legendOpponents").to_owned(),
            ),
            point(&insights.cube, p.accent, t(locale, "legendOwn").to_owned()),
        ]
        .into_iter()
        .flatten()
        .collect();
        if let (Some(other), Some(choice)) = (&self.compare_insights, &self.compare) {
            points.extend(point(&other.cube, p.warning_text, choice.name.to_string()));
        }
        let share = |count: &CubeErrorCount| {
            count.share().map_or_else(
                || "—".to_owned(),
                |share| {
                    format!(
                        "{} ({}/{})",
                        format_percent(locale, share, 0),
                        count.errors,
                        count.opportunities
                    )
                },
            )
        };
        let kind_count = |tendency: &CubeTendency, kind: MistakeKind| match kind {
            MistakeKind::MissedDouble => tendency.missed_doubles,
            MistakeKind::PrematureDouble => tendency.wrong_doubles,
            MistakeKind::WrongTake => tendency.wrong_takes,
            _ => tendency.wrong_passes,
        };
        let mut table =
            div()
                .v_flex()
                .flex_1()
                .min_w(px(320.0))
                .gap(px(2.0))
                .child(Self::header_row(
                    [
                        t(locale, "cubeError"),
                        t(locale, "ownShare"),
                        t(locale, "theirShare"),
                        t(locale, "loss"),
                    ],
                    p,
                ));
        for kind in CUBE_KINDS {
            let own = kind_count(&insights.cube, kind);
            let opponent = kind_count(&insights.opponent_cube_tendency, kind);
            table = table.child(self.focus_row(
                SharedString::from(format!("insight-cube-{}", kind_key(kind))),
                InsightFocus::Cube(kind),
                vec![
                    (cube_kind_label(locale, kind).to_owned(), p.text),
                    (share(&own), p.accent),
                    (share(&opponent), p.muted),
                    (format_decimal(locale, own.loss, 2, 2), p.bad_text),
                ],
                p,
                cx,
            ));
        }
        table = table.child(div().pt(px(6.0)).child(figure(
            t(locale, "cubeVersus"),
            format!(
                "{} · {}",
                rate_text(locale, insights.own_cube.value()),
                rate_text(locale, insights.opponent_cube.value())
            ),
            p.accent,
            p,
        )));
        card(t(locale, "cube"), p)
            .child(note(t(locale, "cubeHint"), p))
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(16.0))
                    .child(
                        div()
                            .id("player-insights-cube-quadrant")
                            .test_support()
                            .role(gpui_kit::Role::Group)
                            .aria_label(t(locale, "cube"))
                            .child(if points.is_empty() {
                                note(t(locale, "noCube"), p).into_any_element()
                            } else {
                                cube_quadrant(
                                    CubeQuadrantConfig {
                                        id: "player-insights-cube-quadrant-chart".into(),
                                        points,
                                        axis_labels: [
                                            t(locale, "doublesLate").to_owned(),
                                            t(locale, "doublesEarly").to_owned(),
                                            t(locale, "takesTooMuch").to_owned(),
                                            t(locale, "passesTooMuch").to_owned(),
                                        ],
                                        locale,
                                    },
                                    p,
                                    window,
                                    cx,
                                )
                                .into_any_element()
                            }),
                    )
                    .child(table),
            )
    }
}

fn kind_key(kind: MistakeKind) -> &'static str {
    match kind {
        MistakeKind::MissedDouble => "missed-double",
        MistakeKind::PrematureDouble => "wrong-double",
        MistakeKind::WrongTake => "wrong-take",
        MistakeKind::WrongPass => "wrong-pass",
        MistakeKind::Checker => "checker",
        MistakeKind::UnclassifiedCube => "unclassified",
    }
}

fn legend(label: SharedString, color: Hsla, p: NeonPalette) -> impl IntoElement {
    div()
        .h_flex()
        .items_center()
        .gap(px(6.0))
        .child(div().w(px(14.0)).h(px(3.0)).rounded(px(1.0)).bg(color))
        .child(div().text_meta().text_color(p.muted).child(label))
}

impl Render for PlayerInsightsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let entity = cx.entity().downgrade();
        let analysis_sources = self.insights.as_ref().map(|i| i.analysis_sources);
        let filters = filter_bar(
            FilterBarOptions {
                id: "player-insights-period",
                filter: self.filter,
                databases: &[],
                analysis_sources,
                loading: self.loading,
                extra_slot: None,
            },
            locale,
            p,
            window,
            cx,
            move |filter, _, cx| {
                let _ = entity.update(cx, |view, cx| view.set_filter(filter, cx));
            },
        );
        let compare_bar = self.render_compare_bar(locale, p, window, cx);
        let root = div()
            .id("player-insights")
            .test_support()
            .v_flex()
            .gap(px(14.0))
            .child(filters)
            .child(compare_bar)
            .when_some(self.error.clone(), |this, error| {
                this.child(
                    StatusBanner::new("player-insights-error", BannerKind::Error, error).palette(p),
                )
            });
        let Some(insights) = self.insights.clone() else {
            return root.child(note(
                if self.loading {
                    I18n::t(locale, "player-directory", "loading")
                } else {
                    t(locale, "noMatches")
                },
                p,
            ));
        };
        if insights.own.decisions == 0 {
            return root
                .child(self.render_summary(&insights, locale, p))
                .child(note(t(locale, "noAnalysis"), p));
        }
        root.child(self.render_summary(&insights, locale, p))
            .child(self.render_radar(&insights, locale, p, window, cx))
            .child(self.render_ranking(&insights, locale, p, cx))
            .child(self.render_focus(locale, p, cx))
            .child(self.render_themes(&insights, locale, p, cx))
            .child(self.render_notes(&insights, locale, p, cx))
            .child(self.render_cube(&insights, locale, p, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configure_app;
    use crate::local_state::LocalUiState;
    use gpui_kit::{WindowOptions, test::TestWindowExt};
    use neondojo::checker_themes::{CheckerTheme, CoachNote};
    use neondojo::player_insights::{CategoryInsight, MatchRecord, NoteInsight, ThemeInsight};
    use uuid::Uuid;

    fn rate(decisions: usize, loss: f64) -> Rate {
        Rate { decisions, loss }
    }

    fn sample_insights() -> PlayerInsights {
        use neondojo::player_insights::{AnalysisSourceMix, CubeStageBreakdown};
        let count = |errors, opportunities| CubeErrorCount {
            errors,
            errors_ge_error: errors as u64,
            blunders: 0,
            blunder_loss: 0.0,
            loss: 0.1 * errors as f64,
            opportunities,
            trend_delta: None,
        };
        let tendency = CubeTendency {
            missed_doubles: count(2, 20),
            wrong_doubles: count(1, 10),
            wrong_takes: count(1, 8),
            wrong_passes: count(3, 12),
        };
        PlayerInsights {
            record: MatchRecord {
                matches: 4,
                wins: 3,
                losses: 1,
            },
            matches: 4,
            analysed_matches: 3,
            analysis_sources: AnalysisSourceMix::default(),
            own: rate(400, 4.0),
            opponent: rate(400, 5.0),
            own_checker: rate(300, 3.0),
            opponent_checker: rate(300, 4.0),
            own_cube: rate(100, 1.0),
            opponent_cube: rate(100, 1.0),
            errors_ge_error: 20,
            blunders: 5,
            blunder_loss: 1.0,
            blunder_rate: Some(1.25),
            blunder_loss_share: Some(0.25),
            luck_per_match: Some(0.12),
            categories: InsightCategory::ALL
                .iter()
                .enumerate()
                .map(|(index, &category)| CategoryInsight {
                    category,
                    own: rate(50, 0.4 + 0.1 * index as f64),
                    opponent: rate(50, 0.7),
                    impact: Some(index as f64 * 0.2 - 0.6),
                    errors_ge_error: 3,
                    blunders: 1,
                    blunder_loss: 0.15,
                    trend_delta: None,
                })
                .collect(),
            themes: CheckerTheme::ALL
                .iter()
                .map(|&theme| ThemeInsight {
                    theme,
                    own: rate(5, 0.3),
                    opponent: rate(4, 0.2),
                    impact: Some(0.1),
                    errors_ge_error: 2,
                    blunders: 0,
                    blunder_loss: 0.0,
                    trend_delta: None,
                })
                .collect(),
            notes: CoachNote::ALL
                .iter()
                .map(|&note| NoteInsight {
                    note,
                    own: rate(2, 0.1),
                    opponent: rate(1, 0.05),
                    impact: Some(0.05),
                    errors_ge_error: 1,
                    blunders: 0,
                    blunder_loss: 0.0,
                    trend_delta: None,
                })
                .collect(),
            cube: tendency,
            opponent_cube_tendency: CubeTendency::default(),
            score_situations: Vec::new(),
            cube_stages: CubeStageBreakdown::default(),
        }
    }

    #[gpui_kit::test]
    fn insights_render_every_section_and_focus_a_group(cx: &mut gpui_kit::TestAppContext) {
        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|cx| {
                    PlayerInsightsView::new(
                        InsightPlayer::Profile(Uuid::new_v4()),
                        StatsFilter::default(),
                        vec![CompareChoice {
                            player: InsightPlayer::Virtual(Uuid::new_v4()),
                            name: "Me".into(),
                        }],
                        cx,
                    )
                })
            })
            .unwrap()
        });
        cx.update(|cx| {
            view.update(cx, |view, cx| {
                view.insights = Some(sample_insights());
                cx.notify();
            });
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            for id in [
                "player-insights-radar",
                "player-insights-compare",
                "player-insights-cube-quadrant",
                "insight-theme-hitting",
                "insight-cube-wrong-pass",
            ] {
                // Sections below the window are laid out but clipped.
                assert!(window.try_find(id).is_some(), "{id}");
            }
            // The largest impact is the last category, Taking.
            let row = "insight-category-Taking";
            assert!(window.find(row).visible());
            window.click(row, cx);
            window.render_frame(cx);
            assert_eq!(
                view.read(cx).focus,
                InsightFocus::Category(InsightCategory::Taking)
            );
            window.click(row, cx);
            assert_eq!(view.read(cx).focus, InsightFocus::All);
        })
        .unwrap();
    }
}
