//! Shared cube decision context, outcomes table, 6-chance table, and
//! Kazaross-XG2 take-point view.

use crate::i18n::current_locale;
use crate::review::score_situation_label;
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::icons::ActionIconName;
use crate::ui::table::{
    self,
    ColumnWidth::{Fill, Fixed},
};
use gpui_kit::{
    App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, Styled, TestSupportExt, Window, base::StyledExt, div,
    prelude::FluentBuilder, px,
};
use neondojo::cube_context::{CubeContext, MatchEquityConversion, TakePointBasis, cube_context};
use neondojo_board::decode_match_context;
use neondojo_i18n::{
    I18n, Param, format_decimal, format_equity, format_percent, localize_decision,
};
use std::rc::Rc;

type CalculateChancesHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
type DisplayUnitHandler = Rc<dyn Fn(CubeEquityUnit, &mut Window, &mut App) + 'static>;

/// Unit of cube outcome values.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum CubeEquityUnit {
    #[default]
    NormalizedCubeful,
    MatchWinningChance,
}

/// The three cube actions / outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CubeOutcome {
    NoDouble,
    DoubleTake,
    DoublePass,
}

/// Saved or live cube evaluation values belonging to the deciding player.
#[derive(Debug, Clone, PartialEq)]
pub struct CubeEvaluationData {
    pub jacoby_cash: bool,
    pub no_double: f64,
    pub double_take: f64,
    pub double_pass: f64,
    pub unit: CubeEquityUnit,
    /// Optional 6 cubeless probabilities: `[win, gammon, bg, opp_win, opp_gammon, opp_bg]`.
    pub probabilities: Option<[f64; 6]>,
}

impl CubeEvaluationData {
    pub fn value(&self, outcome: CubeOutcome) -> f64 {
        match outcome {
            CubeOutcome::NoDouble => self.no_double,
            CubeOutcome::DoubleTake => self.double_take,
            CubeOutcome::DoublePass => self.double_pass,
        }
    }
}

/// True when the opponent would pass a double, yet playing on is worth more
/// than cashing. Delegates to `neondojo_rules::backgammon::cube::too_good_to_double`.
pub fn too_good_to_double(evaluation: &CubeEvaluationData, response: bool) -> bool {
    neondojo_rules::backgammon::cube::too_good_to_double(
        evaluation.no_double,
        evaluation.double_take,
        evaluation.double_pass,
        response,
    )
}

/// Optimal outcome when both sides act correctly, from either player's perspective.
/// Delegates to `neondojo_rules::backgammon::cube::proper_cube_outcome`.
pub fn proper_cube_outcome(evaluation: &CubeEvaluationData, response: bool) -> CubeOutcome {
    if !response && evaluation.jacoby_cash {
        return CubeOutcome::DoublePass;
    }
    match neondojo_rules::backgammon::cube::proper_cube_outcome(
        evaluation.no_double,
        evaluation.double_take,
        evaluation.double_pass,
        response,
    ) {
        neondojo_rules::backgammon::cube::CubeOutcome::NoDouble => CubeOutcome::NoDouble,
        neondojo_rules::backgammon::cube::CubeOutcome::DoubleTake => CubeOutcome::DoubleTake,
        neondojo_rules::backgammon::cube::CubeOutcome::DoublePass => CubeOutcome::DoublePass,
    }
}

/// Formats the concise cube & match score line (`CubeContextLine`).
pub fn format_cube_context_line(
    locale: neondojo_i18n::Locale,
    match_id: &str,
    players: [&str; 2],
    offered_by: Option<usize>,
    with_format: bool,
) -> String {
    let ctx = decode_match_context(match_id);
    let mut parts: Vec<String> = Vec::new();
    if ctx.length > 0 {
        if with_format {
            parts.push(I18n::format(
                locale,
                "app",
                "app.matchLength",
                &[("count", Param::from(ctx.length))],
            ));
        }
        let away = [
            (ctx.length - ctx.scores[0]).max(0),
            (ctx.length - ctx.scores[1]).max(0),
        ];
        if ctx.crawford {
            parts.push(I18n::t(locale, "cube-context", "crawford").to_string());
        } else if away.contains(&1) {
            parts.push(I18n::t(locale, "cube-context", "postCrawford").to_string());
        }
        let away_str = format!(
            "{}, {}",
            I18n::format(
                locale,
                "cube-context",
                "away",
                &[
                    ("player", Param::from(players[0])),
                    ("count", Param::from(away[0])),
                ],
            ),
            I18n::format(
                locale,
                "cube-context",
                "away",
                &[
                    ("player", Param::from(players[1])),
                    ("count", Param::from(away[1])),
                ],
            )
        );
        parts.push(away_str);
    } else if with_format {
        let jacoby_key = if ctx.jacoby { "jacobyOn" } else { "jacobyOff" };
        parts.push(format!(
            "{} · {}",
            I18n::t(locale, "app", "common.moneyGame"),
            I18n::t(locale, "cube-context", jacoby_key)
        ));
    }

    let cube_text = if let Some(doubler) = offered_by.filter(|&d| d <= 1) {
        I18n::format(
            locale,
            "cube-context",
            "cubeOffered",
            &[
                ("player", Param::from(players[doubler])),
                ("value", Param::from(ctx.cube * 2)),
            ],
        )
    } else if let Some(owner) = ctx.owner {
        I18n::format(
            locale,
            "cube-context",
            "cubeOwned",
            &[
                ("value", Param::from(ctx.cube)),
                ("player", Param::from(players[usize::from(owner).min(1)])),
            ],
        )
    } else {
        I18n::format(
            locale,
            "cube-context",
            "cubeCentered",
            &[("value", Param::from(ctx.cube))],
        )
    };
    parts.push(cube_text);
    parts.join(" · ")
}

/// Complete cube decision details panel: outcomes table (3-row offer or 2-row
/// response), `Too good to double` callout, 6-chance cubeless table, and
/// synchronous Kazaross-XG2 take-point summary.
#[derive(IntoElement)]
pub struct CubeDecisionDetailsView {
    id: ElementId,
    match_id: Option<String>,
    /// Absolute color of deciding player (`0` White, `1` Black).
    player: usize,
    /// `true` for Take / Pass response; `false` for Double / No-double offer.
    response: bool,
    players: [SharedString; 2],
    played_action: Option<String>,
    evaluation: Option<CubeEvaluationData>,
    display_unit: Option<CubeEquityUnit>,
    calculating_chances: bool,
    palette: Option<NeonPalette>,
    on_calculate_chances: Option<CalculateChancesHandler>,
    on_display_unit: Option<DisplayUnitHandler>,
}

impl CubeDecisionDetailsView {
    pub fn new(
        id: impl Into<ElementId>,
        player: usize,
        response: bool,
        players: [SharedString; 2],
    ) -> Self {
        Self {
            id: id.into(),
            match_id: None,
            player: player.min(1),
            response,
            players,
            played_action: None,
            evaluation: None,
            display_unit: None,
            calculating_chances: false,
            palette: None,
            on_calculate_chances: None,
            on_display_unit: None,
        }
    }

    pub fn match_id(mut self, match_id: impl Into<String>) -> Self {
        self.match_id = Some(match_id.into());
        self
    }

    pub fn played_action(mut self, action: impl Into<String>) -> Self {
        self.played_action = Some(action.into());
        self
    }

    pub fn display_unit(mut self, unit: Option<CubeEquityUnit>) -> Self {
        self.display_unit = unit;
        self
    }

    pub fn on_display_unit(
        mut self,
        handler: impl Fn(CubeEquityUnit, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_display_unit = Some(Rc::new(handler));
        self
    }

    pub fn evaluation(mut self, evaluation: Option<CubeEvaluationData>) -> Self {
        self.evaluation = evaluation;
        self
    }

    pub fn calculating_chances(mut self, calculating: bool) -> Self {
        self.calculating_chances = calculating;
        self
    }

    pub fn palette(mut self, palette: NeonPalette) -> Self {
        self.palette = Some(palette);
        self
    }

    pub fn on_calculate_chances(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_calculate_chances = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for CubeDecisionDetailsView {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = self
            .palette
            .unwrap_or_else(|| NeonTheme::current_palette(cx));

        let doubler = if self.response {
            1 - self.player
        } else {
            self.player
        };
        let resolved_ctx: Option<CubeContext> = self
            .match_id
            .as_deref()
            .and_then(|mid| cube_context(mid, doubler as i32).ok());

        let mut root = div()
            .id(self.id)
            .test_support()
            .v_flex()
            .gap(px(12.0))
            .w_full();

        if let Some(mid) = self.match_id.as_deref() {
            let line = format_cube_context_line(
                locale,
                mid,
                [self.players[0].as_ref(), self.players[1].as_ref()],
                self.response.then_some(doubler),
                true,
            );
            root = root.child(div().text_meta().text_color(p.muted).child(line));
        }

        if let Some(eval) = &self.evaluation {
            let conversion = self
                .match_id
                .as_deref()
                .and_then(|mid| MatchEquityConversion::for_match_id(mid, self.player as i32));
            let effective_unit = match (self.display_unit, conversion) {
                (Some(unit), Some(_)) => unit,
                _ => eval.unit,
            };
            let converted = effective_unit != eval.unit && conversion.is_some();
            let mwc = effective_unit == CubeEquityUnit::MatchWinningChance;
            let convert_val = |v: f64| -> f64 {
                if !converted {
                    return v;
                }
                let Some(conv) = conversion else {
                    return v;
                };
                match effective_unit {
                    CubeEquityUnit::MatchWinningChance => conv.emg_to_mwc(v),
                    CubeEquityUnit::NormalizedCubeful => conv.mwc_to_emg(v),
                }
            };
            let convert_loss = |native_loss: f64| -> f64 {
                if !converted {
                    return native_loss;
                }
                let Some(conv) = conversion else {
                    return native_loss;
                };
                match effective_unit {
                    CubeEquityUnit::MatchWinningChance => conv.delta_emg_to_mwc(native_loss),
                    CubeEquityUnit::NormalizedCubeful => conv.delta_mwc_to_emg(native_loss),
                }
            };
            let fmt_val = |v: f64| {
                let shown = convert_val(v);
                if mwc {
                    format_percent(locale, shown, 2)
                } else {
                    format_equity(locale, shown)
                }
            };
            let fmt_loss = |native_loss: f64| {
                if native_loss <= 1e-6 {
                    return if mwc {
                        I18n::format(
                            locale,
                            "candidate",
                            "percentagePoints",
                            &[("value", format_decimal(locale, 0.0, 2, 2).into())],
                        )
                    } else {
                        format_decimal(locale, 0.0, 3, 3)
                    };
                }
                let shown = convert_loss(native_loss);
                if mwc {
                    let num = format!("-{}", format_decimal(locale, shown * 100.0, 2, 2));
                    I18n::format(
                        locale,
                        "candidate",
                        "percentagePoints",
                        &[("value", num.into())],
                    )
                } else {
                    format!("-{}", format_decimal(locale, shown, 3, 3))
                }
            };

            let rows: &[CubeOutcome] = if self.response {
                &[CubeOutcome::DoubleTake, CubeOutcome::DoublePass]
            } else {
                &[
                    CubeOutcome::NoDouble,
                    CubeOutcome::DoubleTake,
                    CubeOutcome::DoublePass,
                ]
            };

            let best = if !self.response {
                proper_cube_outcome(eval, false)
            } else if eval.double_take >= eval.double_pass {
                CubeOutcome::DoubleTake
            } else {
                CubeOutcome::DoublePass
            };
            let best_val = eval.value(best);
            // The doubler controls the offer, never the reply. Price the offer
            // against optimal opposition, even when the recorded reply was wrong.
            let action_loss = |outcome| {
                let value = eval.value(outcome);
                (self.response
                    || outcome == CubeOutcome::NoDouble
                    || value == eval.double_take.min(eval.double_pass))
                .then_some((best_val - value).max(0.0))
            };
            let played_outcome =
                self.played_action
                    .as_deref()
                    .and_then(|action| match (self.response, action) {
                        (true, "take") => Some(CubeOutcome::DoubleTake),
                        (true, "drop" | "pass") => Some(CubeOutcome::DoublePass),
                        (false, "no_double" | "no double") => Some(CubeOutcome::NoDouble),
                        // An offer alone tells us nothing about the recorded reply.
                        (false, "double_take") => Some(CubeOutcome::DoubleTake),
                        (false, "double_pass") => Some(CubeOutcome::DoublePass),
                        _ => None,
                    });

            let label_for = |outcome: CubeOutcome| -> String {
                match (self.response, outcome) {
                    (_, CubeOutcome::NoDouble) => {
                        I18n::t(locale, "analysis-source", "noDouble").to_string()
                    }
                    (true, CubeOutcome::DoubleTake) => localize_decision(locale, "take"),
                    (true, CubeOutcome::DoublePass) => localize_decision(locale, "drop"),
                    (false, CubeOutcome::DoubleTake) => {
                        I18n::t(locale, "analysis-source", "doubleTake").to_string()
                    }
                    (false, CubeOutcome::DoublePass) => {
                        I18n::t(locale, "analysis-source", "doublePass").to_string()
                    }
                }
            };

            let unit_caption = if converted {
                format!(
                    "{} ({})",
                    I18n::t(
                        locale,
                        "cube-context",
                        if mwc { "unitMwc" } else { "unitCubeful" }
                    ),
                    I18n::t(locale, "cube-context", "convertedUnit")
                )
            } else {
                I18n::t(
                    locale,
                    "cube-context",
                    if mwc { "unitMwc" } else { "unitCubeful" },
                )
                .to_string()
            };
            let caption = format!(
                "{} · {unit_caption} · {}",
                I18n::t(locale, "cube-context", "outcomes"),
                I18n::format(
                    locale,
                    "cube-context",
                    "perspective",
                    &[("player", Param::from(self.players[self.player].as_ref()))],
                )
            );

            let unit_toggle = conversion.and_then(|_| {
                let handler = self.on_display_unit.clone()?;
                let h_emg = handler.clone();
                let h_mwc = handler;
                Some(
                    div()
                        .id("cube-unit-toggle")
                        .test_support()
                        .h_flex()
                        .items_center()
                        .gap(px(2.0))
                        .child(
                            ActionButton::new("cube-unit-emg")
                                .label("EMG")
                                .active(!mwc)
                                .palette(p)
                                .on_click(move |_, w, cx| {
                                    h_emg(CubeEquityUnit::NormalizedCubeful, w, cx)
                                }),
                        )
                        .child(
                            ActionButton::new("cube-unit-mwc")
                                .label("MWC")
                                .active(mwc)
                                .palette(p)
                                .on_click(move |_, w, cx| {
                                    h_mwc(CubeEquityUnit::MatchWinningChance, w, cx)
                                }),
                        ),
                )
            });

            let layout = table::Layout::new("cube-outcomes", cx);
            let columns = layout.columns([
                (Fill(100.), I18n::t(locale, "board-review", "cubeOption")),
                (Fixed(90.), I18n::t(locale, "app", "common.equity")),
                (Fixed(76.), I18n::t(locale, "candidate", "loss")),
            ]);
            let cell = table::cells(&columns);
            let mut table = table::sized("cube-outcomes", p, columns.map(|(width, _)| width), 6.)
                .accessibility_label(caption.clone())
                .child(layout.aligned_text_header("headings", p, &columns, |i| i >= 1));
            let rows = layout.sorted(rows.iter().copied(), |outcome, col| match col {
                0 => table::SortKey::text(label_for(*outcome)),
                1 => table::SortKey::number(convert_val(eval.value(*outcome))),
                _ => table::SortKey::optional(action_loss(*outcome)),
            });
            for (index, outcome) in rows.into_iter().enumerate() {
                let is_best = outcome == best;
                let is_played = played_outcome == Some(outcome);
                let native_loss = action_loss(outcome);
                table = table.child(
                    table::row(("outcome", index), index + 2, p)
                        .justify_between()
                        .bg(if is_best {
                            p.selected
                        } else if is_played {
                            p.surface_alt
                        } else {
                            p.surface
                        })
                        .child(
                            cell(1)
                                .h_flex()
                                .items_center()
                                .flex_wrap()
                                .gap(px(5.0))
                                .text_table()
                                .font_weight(if is_best || is_played {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(p.text)
                                .child(label_for(outcome))
                                .when(is_best, |this| {
                                    this.child(
                                        div()
                                            .px(px(4.0))
                                            .rounded(px(3.0))
                                            .border_1()
                                            .border_color(p.success_border)
                                            .bg(p.success_bg)
                                            .text_micro()
                                            .text_color(p.success_text)
                                            .child(I18n::t(locale, "cube-context", "best")),
                                    )
                                })
                                .when(is_played, |this| {
                                    this.child(
                                        div()
                                            .id(("cube-outcome-played", index))
                                            .test_support()
                                            .px(px(4.0))
                                            .rounded(px(3.0))
                                            .bg(p.selected)
                                            .text_micro()
                                            .text_color(p.accent)
                                            .child(I18n::t(locale, "candidate", "played")),
                                    )
                                }),
                        )
                        .child(
                            cell(2)
                                .text_right()
                                .text_table()
                                .tabular_nums()
                                .font_weight(if is_best {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(p.text)
                                .child(fmt_val(eval.value(outcome))),
                        )
                        .child(
                            cell(3)
                                .text_right()
                                .text_table()
                                .tabular_nums()
                                .text_color(if native_loss.is_some_and(|v| v > 0.0005) {
                                    p.danger_text
                                } else {
                                    p.muted
                                })
                                .child(native_loss.map_or_else(|| "—".into(), fmt_loss)),
                        ),
                );
            }
            root = root
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .flex_wrap()
                        .child(div().text_meta().text_color(p.muted).child(caption))
                        .when_some(unit_toggle, |el, toggle| el.child(toggle)),
                )
                .child(table::scroll("cube-outcomes-scroll", table));

            if !self.response && too_good_to_double(eval, false) {
                root = root.child(
                    div()
                        .id("cube-too-good-callout")
                        .test_support()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(6.0))
                        .bg(p.warning_bg)
                        .text_label()
                        .text_color(p.warning_text)
                        .child(I18n::t(locale, "cube-context", "tooGood")),
                );
            }

            // 6-chance cubeless table or calculate trigger
            if let Some(probs) = eval.probabilities {
                let name = I18n::t(locale, "cube-context", "chances");
                let columns = [
                    (Fill(0.), name),
                    (Fixed(64.), I18n::t(locale, "cube-context", "win")),
                    (Fixed(72.), I18n::t(locale, "cube-context", "gammon")),
                    (Fixed(82.), I18n::t(locale, "cube-context", "backgammon")),
                ];
                let rows =
                    [self.player, 1 - self.player]
                        .into_iter()
                        .enumerate()
                        .map(|(i, side)| {
                            let prob = |index| {
                                div()
                                    .tabular_nums()
                                    .child(format_percent(locale, probs[index], 1))
                            };
                            (
                                [
                                    table::SortKey::text(&self.players[side]),
                                    table::SortKey::number(probs[i * 3]),
                                    table::SortKey::number(probs[i * 3 + 1]),
                                    table::SortKey::number(probs[i * 3 + 2]),
                                ],
                                [
                                    div()
                                        .font_weight(FontWeight::MEDIUM)
                                        .truncate()
                                        .child(self.players[side].clone()),
                                    prob(i * 3),
                                    prob(i * 3 + 1),
                                    prob(i * 3 + 2),
                                ],
                            )
                        });
                root = root.child(div().id("cube-chances-table").test_support().child(
                    table::summary(
                        table::Layout::new("cube-chances", cx),
                        name,
                        p,
                        columns,
                        rows,
                    ),
                ));
            } else if let Some(handler) = self.on_calculate_chances {
                root = root.child(if self.calculating_chances {
                    div()
                        .text_meta()
                        .text_color(p.muted)
                        .child(I18n::t(locale, "cube-context", "calculatingChances"))
                        .into_any_element()
                } else {
                    ActionButton::new("cube-calculate-chances")
                        .icon(ActionIconName::Analysis)
                        .label(I18n::t(locale, "cube-context", "calculateChances"))
                        .palette(p)
                        .on_click(move |event, window, cx| handler(event, window, cx))
                        .into_any_element()
                });
            } else {
                root = root.child(div().text_meta().text_color(p.muted).child(I18n::t(
                    locale,
                    "cube-context",
                    "chancesUnavailable",
                )));
            }
        }

        // Take-point line from Kazaross-XG2 match equity table (or 25% money play)
        if let Some(ctx) = resolved_ctx {
            let mut take_line = match &ctx.take_point {
                Some(tp) => {
                    let key = match tp.basis {
                        TakePointBasis::Money => "takePointMoney",
                        TakePointBasis::MatchEquityTable => "takePointMatch",
                    };
                    I18n::format(
                        locale,
                        "cube-context",
                        key,
                        &[
                            ("value", Param::from(format_percent(locale, tp.value, 1))),
                            ("table", Param::from(tp.table.as_deref().unwrap_or(""))),
                        ],
                    )
                }
                None => I18n::t(locale, "cube-context", "takePointUnavailable").to_string(),
            };

            if ctx.take_point.is_some()
                && let Some(probs) = self.evaluation.as_ref().and_then(|e| e.probabilities)
            {
                let taker_wins = if self.response { probs[0] } else { probs[3] };
                take_line.push(' ');
                take_line.push_str(&I18n::format(
                    locale,
                    "cube-context",
                    "takerChance",
                    &[
                        ("player", Param::from(self.players[1 - doubler].as_ref())),
                        ("value", Param::from(format_percent(locale, taker_wins, 1))),
                    ],
                ));
            }

            root = root.child(
                div()
                    .v_flex()
                    .gap(px(4.0))
                    .child(
                        div()
                            .id("cube-take-point")
                            .test_support()
                            .text_meta()
                            .tabular_nums()
                            .text_color(p.muted)
                            .child(take_line),
                    )
                    .when(
                        ctx.gammon_values.is_some() || ctx.score_situation.is_some(),
                        |el| {
                            el.child(
                                div()
                                    .id("cube-gammon-values")
                                    .test_support()
                                    .h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.0))
                                    .when_some(ctx.gammon_values, |row, gv| {
                                        row.child(
                                            div()
                                                .text_micro()
                                                .tabular_nums()
                                                .text_color(p.muted)
                                                .child(I18n::format(
                                                    locale,
                                                    "cube-context",
                                                    "gammonValues",
                                                    &[
                                                        (
                                                            "doubler",
                                                            Param::from(format_decimal(
                                                                locale, gv.doubler, 2, 2,
                                                            )),
                                                        ),
                                                        (
                                                            "taker",
                                                            Param::from(format_decimal(
                                                                locale, gv.taker, 2, 2,
                                                            )),
                                                        ),
                                                    ],
                                                )),
                                        )
                                    })
                                    .when_some(ctx.score_situation, |row, sit| {
                                        row.child(
                                            div()
                                                .px(px(6.0))
                                                .py(px(1.0))
                                                .rounded(px(4.0))
                                                .bg(p.surface_alt)
                                                .border_1()
                                                .border_color(p.border)
                                                .text_micro()
                                                .text_color(p.text)
                                                .child(score_situation_label(locale, sit)),
                                        )
                                    }),
                            )
                        },
                    ),
            );
        }

        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_recorded_cash_overrides_the_offer_tie() {
        let mut data = CubeEvaluationData {
            no_double: 1.0,
            double_take: 1.2,
            double_pass: 1.0,
            unit: CubeEquityUnit::NormalizedCubeful,
            probabilities: None,
            jacoby_cash: false,
        };
        assert_eq!(proper_cube_outcome(&data, false), CubeOutcome::NoDouble);
        data.jacoby_cash = true;
        assert_eq!(proper_cube_outcome(&data, false), CubeOutcome::DoublePass);
        assert!(!too_good_to_double(&data, false));
    }

    #[test]
    fn detects_too_good_and_proper_cube_outcome_for_offer_and_response() {
        let too_good = CubeEvaluationData {
            jacoby_cash: false,
            no_double: 1.15,
            double_take: 1.25,
            double_pass: 1.0,
            unit: CubeEquityUnit::NormalizedCubeful,
            probabilities: None,
        };
        assert!(too_good_to_double(&too_good, false));
        assert_eq!(proper_cube_outcome(&too_good, false), CubeOutcome::NoDouble);

        let clear_double_take = CubeEvaluationData {
            jacoby_cash: false,
            no_double: 0.45,
            double_take: 0.62,
            double_pass: 1.0,
            unit: CubeEquityUnit::NormalizedCubeful,
            probabilities: None,
        };
        assert!(!too_good_to_double(&clear_double_take, false));
        assert_eq!(
            proper_cube_outcome(&clear_double_take, false),
            CubeOutcome::DoubleTake
        );

        let clear_double_pass = CubeEvaluationData {
            jacoby_cash: false,
            no_double: 0.85,
            double_take: 1.18,
            double_pass: 1.0,
            unit: CubeEquityUnit::NormalizedCubeful,
            probabilities: None,
        };
        assert!(!too_good_to_double(&clear_double_pass, false));
        assert_eq!(
            proper_cube_outcome(&clear_double_pass, false),
            CubeOutcome::DoublePass
        );

        // Responder's values are negated relative to the doubler.
        let responder_take = CubeEvaluationData {
            jacoby_cash: false,
            no_double: -0.45,
            double_take: -0.62,
            double_pass: -1.0,
            unit: CubeEquityUnit::NormalizedCubeful,
            probabilities: None,
        };
        assert_eq!(
            proper_cube_outcome(&responder_take, true),
            CubeOutcome::DoubleTake
        );
    }
}
