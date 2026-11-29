use super::super::{candidate_data::candidate_notation, state::ActionCb};
use super::{field, label, rows};
use crate::{theme::NeonTypographyExt, ui::action_button::ActionButton};
use gpui_kit::{
    IntoElement, ParentElement, Styled, base::StyledExt, component::WindowExt, div, px,
};
use neondojo::{
    model::Position,
    position_rollouts::{LocalRolloutResult, RolloutSubject},
};
use neondojo_i18n::{Locale, format_decimal, format_equity_digits, format_int, format_percent};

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

pub(super) fn local(
    locale: Locale,
    result: &LocalRolloutResult,
    pos: Option<&Position>,
    preview: Option<ActionCb<String>>,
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
        .child(div().text_label().child(label(locale, "neongammon")))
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
            format!(
                "{} · {} · {} · {}",
                field(locale, "bearoff", yn(result.bearoff_db)),
                field(locale, "cubeAvailable", yn(result.cube_enabled)),
                field(locale, "cubeLimit", result.max_cube_value),
                field(locale, "beaver", yn(result.beaver))
            ),
            field(
                locale,
                "streamSeeds",
                result
                    .stream_seeds
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" · "),
            ),
        ]));
    if checker && result.lines.len() < result.choices.len() {
        for (i, choice) in result.choices.iter().enumerate() {
            let name = pos.map_or_else(
                || choice.notation.clone(),
                |p| candidate_notation(locale, p, &choice.notation),
            );
            body = body.child(format!("{} · {name}", if i == 0 { "A" } else { "B" }));
        }
    }
    for (i, line) in result.lines.iter().enumerate() {
        let mut caption = source_line(locale, &line.label);
        if checker && let Some(p) = pos {
            caption = candidate_notation(locale, p, &line.label);
        }
        let mut row = div()
            .v_flex()
            .gap(px(2.))
            .child(div().text_label().child(caption));
        let precision = if !checker && line.label == "double_pass" {
            label(locale, "ruleValue").to_owned()
        } else {
            field(
                locale,
                "se",
                line.standard_error
                    .map(number)
                    .unwrap_or_else(|| "—".into()),
            )
        };
        row = row.child(format!(
            "{} · {} · {precision}",
            equity(line.equity),
            field(locale, "trials", format_int(locale, i64::from(line.trials)))
        ));
        if let Some(probabilities) = &line.probabilities {
            row = row.child(outcome_text(locale, probabilities));
        }
        if checker && let Some(cb) = &preview {
            let cb = cb.clone();
            let notation = line.label.clone();
            row = row.child(
                ActionButton::new(("rollout-preview", i))
                    .tab_stop()
                    .label(label(locale, "preview"))
                    .on_click(move |_, w, cx| {
                        w.close_dialog(cx);
                        cb(notation.clone(), w, cx);
                    }),
            );
        }
        body = body.child(row);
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
                body = body.child(label(locale, "tooClose"));
            }
        } else {
            body = body.child(label(locale, "noInterval"));
        }
    }
    body
}
