use super::super::state::run_facade;
use super::{
    facade, field, label, read_result,
    results::{outcome_text, source_line},
    rows, show_dialog,
};
use crate::{
    i18n::current_locale,
    theme::{NeonTheme, NeonTypographyExt},
    tokio_bridge::TokioBridge,
    ui::action_button::ActionButton,
};
use gpui_kit::{
    App, AppContext, Context, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, base::StyledExt, div, px,
};
use neondojo::import::XgRolloutDetail;
use neondojo_i18n::{Locale, format_decimal, format_equity_digits, format_int};
use uuid::Uuid;

pub(super) fn open(
    id: Uuid,
    slot: Option<u8>,
    subtitle: String,
    window: &mut Window,
    cx: &mut App,
) {
    let locale = current_locale(cx);
    let view = cx.new(|cx| {
        let mut view = ImportedDialog {
            id,
            slot,
            detail: None,
            error: None,
            sections: [false; 3],
        };
        view.load(cx);
        view
    });
    show_dialog(
        view,
        label(locale, "details"),
        format!("eXtreme Gammon · {subtitle}"),
        window,
        cx,
    );
}

struct ImportedDialog {
    id: Uuid,
    slot: Option<u8>,
    detail: Option<XgRolloutDetail>,
    error: Option<String>,
    sections: [bool; 3],
}

impl ImportedDialog {
    fn load(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        let Some(facade) = facade(cx) else {
            self.error = Some(label(current_locale(cx), "offline").into());
            return;
        };
        let (id, slot) = (self.id, self.slot);
        let read = TokioBridge::spawn_read(
            cx,
            run_facade(move || async move { facade.get_imported_rollout(id, slot).await }),
        );
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |s, cx| {
                match read_result(result, current_locale(cx)) {
                    Ok(detail) => s.detail = Some(detail),
                    Err(err) => s.error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for ImportedDialog {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let mut body = div()
            .id("imported-rollout-detail")
            .max_h(w.viewport_size().height * 0.7)
            .overflow_y_scroll()
            .v_flex()
            .gap(px(8.))
            .text_table();
        if let Some(err) = &self.error {
            return body
                .child(div().text_color(p.danger_text).child(err.clone()))
                .child(
                    ActionButton::new("imported-rollout-retry")
                        .label(label(locale, "refresh"))
                        .tab_stop()
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.load(cx);
                            cx.notify();
                        })),
                );
        }
        let Some(detail) = &self.detail else {
            return body.child(label(locale, "loading"));
        };
        let status = if detail.user_interrupted {
            "interrupted"
        } else {
            "recorded"
        };
        let perspective = if self.slot.is_some() {
            "mover"
        } else {
            "offerer"
        };
        body = body.child(format!(
            "eXtreme Gammon {} · {} · {}",
            detail.engine_version.as_deref().unwrap_or(""),
            label(locale, status),
            label(locale, perspective)
        ));
        for line in &detail.lines {
            let eq = line
                .equity
                .map(|x| format_equity_digits(locale, x, 4))
                .unwrap_or_else(|| "—".into());
            let err = line
                .confidence_95
                .map(|x| format!("±{}", format_decimal(locale, x, 4, 6)))
                .unwrap_or_else(|| "—".into());
            body = body.child(rows([
                source_line(locale, &line.label),
                field(
                    locale,
                    "trialCount",
                    format_int(locale, i64::from(line.trials)),
                ),
                format!(
                    "{} · {}",
                    field(locale, "normalized", eq),
                    field(locale, "confidence95", err)
                ),
            ]));
        }
        for (ix, key) in ["settings", "outcomes", "firstRolls"]
            .into_iter()
            .enumerate()
        {
            body = body.child(
                ActionButton::new(key)
                    .label(label(locale, key))
                    .active(self.sections[ix])
                    .tab_stop()
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.sections[ix] = !s.sections[ix];
                        cx.notify();
                    })),
            );
            if self.sections[ix] {
                let values = match ix {
                    0 => settings(locale, detail),
                    1 => outcomes(locale, detail),
                    _ => first_rolls(locale, detail),
                };
                body = body.child(rows(values));
            }
        }
        body
    }
}

fn outcomes(locale: Locale, detail: &XgRolloutDetail) -> Vec<String> {
    let mut values = Vec::new();
    for line in &detail.lines {
        values.push(source_line(locale, &line.label));
        if let Some(p) = &line.outcomes {
            values.push(outcome_text(
                locale,
                &[
                    p.win,
                    p.win_gammon,
                    p.win_backgammon,
                    p.lose,
                    p.lose_gammon,
                    p.lose_backgammon,
                ],
            ));
        } else if line.trials > 0 {
            values.push(label(locale, "invalidProbabilities").to_owned());
        }
        values.push(field(
            locale,
            "rawResults",
            vector(locale, &line.raw.raw_result),
        ));
        values.push(field(
            locale,
            "rawMwc",
            format_decimal(locale, line.raw.raw_mwc, 0, 7),
        ));
        values.push(field(
            locale,
            "rawConfidence",
            format_decimal(locale, line.raw.raw_confidence_95, 0, 7),
        ));
    }
    if let Some(raw) = &detail.inactive_secondary {
        values.extend([
            label(locale, "inactive").into(),
            field(locale, "rawResults", vector(locale, &raw.raw_result)),
            field(locale, "rawMwc", format_decimal(locale, raw.raw_mwc, 0, 7)),
            field(
                locale,
                "rawConfidence",
                format_decimal(locale, raw.raw_confidence_95, 0, 7),
            ),
        ]);
    }
    let prev = &detail.previous;
    values.extend([
        label(locale, "previous").into(),
        field(locale, "levelCode", prev.level),
        field(locale, "rawResults", vector(locale, &prev.raw_result)),
        field(
            locale,
            "no_double",
            format_decimal(locale, prev.no_double, 0, 7),
        ),
        field(
            locale,
            "double_take",
            format_decimal(locale, prev.double_take, 0, 7),
        ),
    ]);
    values
}

fn vector(locale: Locale, values: &[f64]) -> String {
    values
        .iter()
        .map(|&n| format_decimal(locale, n, 0, 8))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn settings(locale: Locale, detail: &XgRolloutDetail) -> Vec<String> {
    let s = &detail.settings;
    let yes = |v: bool| label(locale, if v { "on" } else { "off" });
    let dec = |v| format_decimal(locale, v, 0, 8);
    let level = |key: &str, code: i32| {
        detail
            .level_names
            .get(key)
            .map_or_else(|| code.to_string(), |name| format!("{name} ({code})"))
    };
    vec![
        field(locale, "duration", dec(detail.duration_seconds)),
        field(locale, "extended", yes(detail.extended)),
        field(locale, "doubleFirst", yes(detail.double_first)),
        field(locale, "cubeless", yes(s.cubeless)),
        field(locale, "minimum", s.min_trials),
        field(locale, "maximum", s.max_trials),
        field(locale, "errorLimited", yes(s.error_limited)),
        field(locale, "errorLimit", dec(s.error_limit)),
        field(locale, "timeLimited", yes(s.time_limited)),
        field(locale, "minutes", s.time_limit_minutes),
        field(
            locale,
            "checkerLevels",
            format!(
                "{} / {}",
                level("checker_level_early", s.checker_level_early),
                level("checker_level_late", s.checker_level_late)
            ),
        ),
        field(
            locale,
            "cubeLevels",
            format!(
                "{} / {}",
                level("cube_level_early", s.cube_level_early),
                level("cube_level_late", s.cube_level_late)
            ),
        ),
        field(locale, "cutoff", s.level_cutoff),
        field(locale, "truncated", yes(s.truncated)),
        field(locale, "truncation", s.truncation),
        field(
            locale,
            "truncationLevel",
            level("truncation_level", s.truncation_level),
        ),
        field(locale, "bearoffCode", s.bearoff_truncation),
        field(locale, "variance", yes(s.variance_reduction)),
        field(locale, "rotation", s.dice_rotation),
        field(locale, "seed", s.configured_seed),
        field(locale, "effectiveSeed", s.effective_seed),
        field(locale, "searchInterval", dec(s.search_interval)),
        field(locale, "rollBoth", yes(s.roll_both)),
        field(locale, "openingRoll", yes(s.first_roll)),
        field(locale, "doubleMultiple", yes(s.do_double)),
        field(locale, "multiMin", s.multiple_min_trials),
        field(
            locale,
            "stopAll",
            format!(
                "{} · {}",
                yes(s.multiple_stop_all),
                dec(s.multiple_stop_all_value)
            ),
        ),
        field(
            locale,
            "stopOne",
            format!(
                "{} · {}",
                yes(s.multiple_stop_one),
                dec(s.multiple_stop_one_value)
            ),
        ),
        field(locale, "asTake", yes(s.as_take)),
        field(
            locale,
            "reserved",
            format!(
                "met={} · fixed={} · filler={}",
                s.met, detail.fixed, detail.filler
            ),
        ),
    ]
}

fn first_rolls(locale: Locale, detail: &XgRolloutDetail) -> Vec<String> {
    let stats = |sum, squares, deviation| vector(locale, &[sum, squares, deviation]);
    let mut result = vec![label(locale, "rollColumns").into()];
    for r in &detail.first_rolls {
        let slot = if r.slot == 0 {
            label(locale, "total").to_owned()
        } else {
            field(locale, "slot", r.slot)
        };
        result.push(format!(
            "{slot} · {} · ① {}    ② {}",
            format_int(locale, i64::from(r.trials)),
            stats(r.sum1, r.sum_squares1, r.deviation1),
            stats(r.sum2, r.sum_squares2, r.deviation2)
        ));
    }
    result
}
