use super::super::{candidate_data::candidate_notation, state::ActionCb};
use super::{field, label, rows};
use crate::{
    theme::{NeonPalette, NeonTypographyExt},
    ui::{
        action_button::ActionButton,
        banners::{BannerKind, StatusBanner},
        icons::ActionIconName,
        table::{
            self,
            ColumnWidth::{Fill, Fixed},
        },
    },
};
use gpui_kit::{
    FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
    base::StyledExt,
    component::{WindowExt, tooltip::Tooltip},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::{
    model::Position,
    position_rollouts::{LocalRolloutResult, RolloutSubject},
};
use neondojo_i18n::{
    I18n, Locale, format_decimal, format_equity_digits, format_int, format_percent,
};

pub(super) fn outcome_text(locale: Locale, probabilities: &[f64]) -> String {
    let names = ["win", "winGammon", "winBg", "lose", "loseGammon", "loseBg"];
    names
        .iter()
        .zip(probabilities)
        .map(|(key, &value)| field(locale, key, format_percent(locale, value, 2)))
        .collect::<Vec<_>>()
        .join("   ")
}

pub(super) fn source_line(locale: Locale, name: &str) -> String {
    match name {
        "checker" => label(locale, "checkerLine").to_owned(),
        "no_double" | "double_take" | "double_pass" | "double_beaver" => {
            neondojo_i18n::I18n::t(locale, "rollouts", name).to_owned()
        }
        _ => name.to_owned(),
    }
}

/// The rules the trials were played under. `engine` is the rollout's heading
/// key: BGBlitz and PureTD rollouts enforce no custom cube limit.
fn rules(locale: Locale, engine: &str, result: &LocalRolloutResult) -> String {
    let yn = |value: bool| label(locale, if value { "on" } else { "off" });
    [
        Some(field(locale, "bearoff", yn(result.bearoff_db))),
        Some(field(locale, "cubeAvailable", yn(result.cube_enabled))),
        (!matches!(engine, "tachiai" | "puretd"))
            .then(|| field(locale, "cubeLimit", result.max_cube_value)),
        Some(field(locale, "beaver", yn(result.beaver))),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

/// The dice seeds of the lines; one seed when the plays share their dice.
fn stream_seeds(locale: Locale, result: &LocalRolloutResult) -> String {
    match result.stream_seeds.as_slice() {
        [seed, other] if seed == other => format!(
            "{} · {}",
            field(locale, "streamSeeds", seed),
            label(locale, "sharedDice")
        ),
        seeds => field(
            locale,
            "streamSeeds",
            seeds
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" · "),
        ),
    }
}

/// A finished rollout. `engine` is its heading key: `tachiai`, `puretd` or `neongammon`.
pub(super) fn local(
    locale: Locale,
    engine: &'static str,
    result: &LocalRolloutResult,
    pos: Option<&Position>,
    preview: Option<ActionCb<String>>,
    p: NeonPalette,
    cx: &gpui_kit::App,
) -> impl IntoElement + use<> {
    let number = |n| format_decimal(locale, n, 3, 5);
    let equity = |n| format_equity_digits(locale, n, 4);
    let checker = matches!(result.subject, RolloutSubject::Checker);
    let role = if checker {
        "mover"
    } else if result.responder {
        "responder"
    } else {
        "offerer"
    };
    let unit = neondojo_i18n::I18n::t(locale, "rollouts", &result.equity_unit);
    let side = label(locale, if result.player == 0 { "white" } else { "black" });
    let mut body = div()
        .v_flex()
        .gap(px(7.))
        .child(div().text_label().child(label(locale, engine)))
        .child(format!("{} · {side} · {}", label(locale, role), unit))
        .child(format!(
            "{} · {} · {}",
            field(
                locale,
                "trials",
                format_int(locale, i64::from(result.trials))
            ),
            field(locale, "seed", result.seed),
            result
                .truncation_plies
                .map(|v| field(locale, "halfMoves", v))
                .unwrap_or_else(|| label(locale, "full").into())
        ));
    let yn = |value: bool| label(locale, if value { "on" } else { "off" });
    body = body
        .child(crate::review::cube_details::format_cube_context_line(
            locale,
            &result.evaluation_match_id,
            [label(locale, "white"), label(locale, "black")],
            None,
            true,
        ))
        .child(rows([
            format!(
                "{} · {}",
                field(locale, "checkerPolicy", result.checker_plies),
                field(locale, "cubePolicy", result.cube_plies)
            ),
            rules(locale, engine, result),
            stream_seeds(locale, result),
        ]));
    if result.variance_reduction {
        body = body.child(field(locale, "varianceReduction", yn(true)));
    }
    if checker && result.lines.len() < result.choices.len() {
        for (i, choice) in result.choices.iter().enumerate() {
            let name = pos.map_or_else(
                || choice.notation.clone(),
                |p| candidate_notation(locale, p, &choice.notation),
            );
            body = body.child(format!("{} · {name}", if i == 0 { "A" } else { "B" }));
        }
    }
    if !result.lines.is_empty() {
        let best_idx = result
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.equity.is_finite())
            .max_by(|(_, a), (_, b)| a.equity.total_cmp(&b.equity))
            .map(|(idx, _)| idx);

        let layout = table::Layout::new("local-rollout-comparison-grid", cx);
        let widths = layout.widths([
            Fill(118.),
            Fixed(68.),
            Fixed(68.),
            Fixed(78.),
            Fixed(74.),
            Fixed(44.),
            Fixed(44.),
            Fixed(44.),
            Fixed(44.),
            Fixed(44.),
            Fixed(44.),
        ]);
        let headings: [(&str, Option<&str>); 11] = [
            (
                if checker {
                    I18n::t(locale, "app", "common.move")
                } else {
                    I18n::t(locale, "board-review", "cubeOption")
                },
                None,
            ),
            (I18n::t(locale, "app", "common.equity"), None),
            (label(locale, "seShort"), Some(label(locale, "se"))),
            (
                label(locale, "confidence95Short"),
                Some(label(locale, "confidence95Local")),
            ),
            (label(locale, "trialCount"), Some(label(locale, "trials"))),
            ("W", None),
            ("WG", None),
            ("WBG", None),
            ("L", None),
            ("LG", None),
            ("LBG", None),
        ];
        let mut grid = table::sized("local-rollout-comparison-grid", p, widths, 4.).child(
            table::header("headings", p).gap(px(4.)).children(
                headings.into_iter().enumerate().map(|(i, (heading, tip))| {
                    widths[i]
                        .apply(if i == 0 {
                            layout.heading(i, heading, p)
                        } else {
                            layout.heading_end(i, heading, p)
                        })
                        .when_some(tip, |head, text| {
                            head.tooltip(move |w, cx| Tooltip::new(text).build(w, cx))
                        })
                }),
            ),
        );

        let lines = layout.sorted(result.lines.iter().enumerate(), |(_, line), col| {
            use table::SortKey as Key;
            match col {
                0 => Key::text(source_line(locale, &line.label)),
                1 => Key::number(line.equity),
                2 | 3 => Key::optional(line.standard_error),
                4 => Key::number(line.trials),
                5..=10 => Key::optional(
                    line.probabilities
                        .as_ref()
                        .and_then(|p| p.get(col - 5).copied()),
                ),
                _ => Key::Missing,
            }
        });
        for (row, (i, line)) in lines.into_iter().enumerate() {
            let is_leading = best_idx == Some(i);
            let mut caption = source_line(locale, &line.label);
            if checker && let Some(pos) = pos {
                caption = candidate_notation(locale, pos, &line.label);
            }
            let (se_text, se_tip, ci_text) = if !checker && line.label == "double_pass" {
                (
                    label(locale, "ruleValueShort").to_owned(),
                    Some(label(locale, "ruleValue")),
                    "—".to_owned(),
                )
            } else if let Some(se) = line.standard_error {
                (
                    number(se),
                    None,
                    format!("±{}", format_decimal(locale, 1.96 * se, 3, 4)),
                )
            } else {
                ("—".to_owned(), None, "—".to_owned())
            };
            let probs = line.probabilities.as_deref();
            let prob_cell = |idx: usize| -> String {
                probs
                    .and_then(|slice| slice.get(idx))
                    .map(|&v| format_percent(locale, v, 1))
                    .unwrap_or_else(|| "—".to_owned())
            };

            let move_cell = widths[0]
                .apply(table::cell(1))
                .h_flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .font_weight(if is_leading {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if is_leading { p.accent } else { p.text })
                        .child(caption),
                )
                .when(checker && preview.is_some(), |el| {
                    let cb = preview.as_ref().expect("checked").clone();
                    let notation = line.label.clone();
                    el.child(
                        ActionButton::new(SharedString::from(format!("rollout-preview-{i}")))
                            .tab_stop()
                            .dense_nav()
                            .icon(ActionIconName::View)
                            .tooltip(label(locale, "preview"))
                            .palette(p)
                            .on_click(move |_, w, cx| {
                                w.close_dialog(cx);
                                cb(notation.clone(), w, cx);
                            }),
                    )
                });

            grid = grid.child(
                table::row(
                    SharedString::from(format!("rollout-line-{}", line.label)),
                    row + 2,
                    p,
                )
                .gap(px(4.))
                .bg(if is_leading { p.selected } else { p.surface })
                .text_table()
                .tabular_nums()
                .child(move_cell)
                .child(
                    widths[1]
                        .apply(table::cell(2))
                        .text_right()
                        .font_weight(if is_leading {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(p.text)
                        .child(equity(line.equity)),
                )
                .child(
                    widths[2]
                        .apply(table::cell(3))
                        .text_right()
                        .text_color(p.muted)
                        .child(
                            div()
                                .id(SharedString::from(format!("local-rollout-se-{i}")))
                                .when_some(se_tip, |el, tip_text| {
                                    el.tooltip(move |w, cx| Tooltip::new(tip_text).build(w, cx))
                                })
                                .child(se_text),
                        ),
                )
                .child(
                    widths[3]
                        .apply(table::cell(4))
                        .text_right()
                        .text_color(p.muted)
                        .child(ci_text),
                )
                .child(
                    widths[4]
                        .apply(table::cell(5))
                        .text_right()
                        .text_color(p.muted)
                        .child(format_int(locale, i64::from(line.trials))),
                )
                .children((0..6).map(|idx| {
                    widths[5 + idx]
                        .apply(table::cell(6 + idx))
                        .text_right()
                        .text_color(if idx % 3 == 0 { p.text } else { p.muted })
                        .child(prob_cell(idx))
                })),
            );
        }

        body = body.child(table::scroll("local-rollout-comparison-scroll", grid));
    }
    if let Some(pr) = &result.pre_roll_probabilities {
        body = body.child(field(locale, "preRoll", outcome_text(locale, pr)));
    }
    if let Some(gap) = result.gap {
        let basis = if checker {
            "checkerGap"
        } else if result.responder {
            "responseGap"
        } else {
            "cubeGap"
        };
        body = body.child(field(locale, basis, equity(gap)));
        if let Some([lo, hi]) = result.gap_interval {
            body = body.child(field(
                locale,
                "gapInterval",
                format!("[{}, {}]", equity(lo), equity(hi)),
            ));
            if lo <= 0. && hi >= 0. {
                body = body.child(
                    StatusBanner::new(
                        "rollout-too-close-banner",
                        BannerKind::Warning,
                        label(locale, "tooClose"),
                    )
                    .palette(p),
                );
            }
        } else {
            body = body.child(label(locale, "noInterval"));
        }
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tachiai_rollout_names_no_cube_limit() {
        let id = uuid::Uuid::nil();
        let result: LocalRolloutResult = serde_json::from_value(serde_json::json!({
            "subject": "checker", "occurrence_id": id, "match_uuid": id,
            "source_revision": 1, "game_no": 1, "source_action": "",
            "gnubg_match_id": "", "evaluation_match_id": "", "before_board": [],
            "choices": [], "player": 0, "responder": false, "trials": 36,
            "truncation_plies": null, "seed": 1, "stream_seeds": [1, 1],
            "checker_plies": 1, "cube_plies": 1, "bearoff_db": true,
            "cube_enabled": false, "beaver": false, "max_cube_value": 32768,
            "equity_unit": "cubeless_equity", "lines": [],
            "pre_roll_probabilities": null, "gap": null, "gap_interval": null,
        }))
        .unwrap();
        // The heading keys the dialog passes for a saved rollout's engine.
        let engine = |id: &str| {
            super::super::local::job_engine(Some(&neondojo::settings::EngineSnapshot {
                engine_id: id.into(),
                gnubg_path: "gnubg".into(),
                engine_version: None,
                gnubg_threads: None,
                gnubg_move_filter: None,
                neongammon: None,
                tachiai: None,
                puretd: None,
            }))
            .1
        };
        let limit = label(Locale::En, "cubeLimit");
        let neongammon = rules(Locale::En, engine("neongammon"), &result);
        assert!(
            neongammon.contains(&format!("{limit} · 32768")),
            "{neongammon}"
        );
        // BGBlitz and PureTD rollouts have none.
        for id in ["tachiai", "puretd"] {
            let line = rules(Locale::En, engine(id), &result);
            assert!(!line.contains(limit) && !line.contains("32768"), "{line}");
            assert_eq!(line.matches(" · ").count(), 5, "{line}");
        }
        // Each key is also the rollout's heading in the catalog.
        assert_eq!(label(Locale::En, engine("tachiai")), "TachiAI rollout");
        assert_eq!(label(Locale::En, engine("puretd")), "PureTD rollout");
        assert_eq!(
            label(Locale::En, engine("neongammon")),
            "NeonGammon rollout"
        );
    }
}
