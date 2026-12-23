use super::{
    facade, field, label,
    results::{outcome_text, source_line},
    rows, show_dialog,
};
use crate::{
    i18n::{current_locale, format_facade_task_result},
    theme::{NeonTheme, NeonTypographyExt},
    tokio_bridge::TokioBridge,
    ui::{
        action_button::ActionButton,
        table::{
            self,
            ColumnWidth::{Fill, Fixed},
        },
    },
};
use gpui_kit::{
    App, AppContext, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, base::StyledExt,
    component::tooltip::Tooltip, div, prelude::FluentBuilder, px,
};
use neondojo::import::XgRolloutDetail;
use neondojo_i18n::{
    I18n, Locale, format_decimal, format_equity_digits, format_int, format_percent,
};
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
        let read = TokioBridge::read(cx, move || async move {
            facade.get_imported_rollout(id, slot).await
        });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |s, cx| {
                match format_facade_task_result(current_locale(cx), result) {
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
        let engine_title = match detail.engine_version.as_deref().map(str::trim) {
            Some(v) if !v.is_empty() => format!("eXtreme Gammon {v}"),
            _ => "eXtreme Gammon".to_owned(),
        };
        body = body.child(
            crate::ui::modal::dialog_card(p).py(px(8.)).child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .text_meta()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(engine_title),
                    )
                    .child(div().text_color(p.muted).child("·"))
                    .child(div().text_color(p.muted).child(label(locale, status)))
                    .child(div().text_color(p.muted).child("·"))
                    .child(div().text_color(p.muted).child(label(locale, perspective))),
            ),
        );
        if !detail.lines.is_empty() {
            let best_idx = detail
                .lines
                .iter()
                .enumerate()
                .filter_map(|(i, l)| l.equity.filter(|v| v.is_finite()).map(|v| (i, v)))
                .max_by(|(_, a), (_, b)| a.total_cmp(b))
                .map(|(i, _)| i);

            let layout = table::Layout::new("imported-rollout-comparison-grid", cx);
            let widths = layout.widths([
                Fill(110.),
                Fixed(74.),
                Fixed(68.),
                Fixed(82.),
                Fixed(44.),
                Fixed(44.),
                Fixed(44.),
                Fixed(44.),
                Fixed(44.),
                Fixed(44.),
            ]);
            let headings: [(&str, Option<&str>); 10] = [
                (I18n::t(locale, "board-review", "cubeOption"), None),
                (label(locale, "trialCount"), Some(label(locale, "trials"))),
                (I18n::t(locale, "app", "common.equity"), None),
                (
                    label(locale, "confidence95Short"),
                    Some(label(locale, "confidence95")),
                ),
                ("W", None),
                ("WG", None),
                ("WBG", None),
                ("L", None),
                ("LG", None),
                ("LBG", None),
            ];
            let mut grid = table::sized("imported-rollout-comparison-grid", p, widths, 4.).child(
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
            let lines = layout.sorted(detail.lines.iter().enumerate(), |(_, line), col| {
                use table::SortKey as Key;
                match col {
                    0 => Key::text(source_line(locale, &line.label)),
                    1 => Key::number(line.trials),
                    2 => Key::optional(line.equity),
                    3 => Key::optional(line.confidence_95),
                    4..=9 => Key::optional(line.outcomes.as_ref().map(|o| {
                        [
                            o.win,
                            o.win_gammon,
                            o.win_backgammon,
                            o.lose,
                            o.lose_gammon,
                            o.lose_backgammon,
                        ][col - 4]
                    })),
                    _ => Key::Missing,
                }
            });
            for (row, (i, line)) in lines.into_iter().enumerate() {
                let is_leading = best_idx == Some(i);
                let eq = line
                    .equity
                    .map(|x| format_equity_digits(locale, x, 4))
                    .unwrap_or_else(|| "—".into());
                let err = line
                    .confidence_95
                    .map(|x| format!("±{}", format_decimal(locale, x, 4, 6)))
                    .unwrap_or_else(|| "—".into());
                let probs = line.outcomes.as_ref().map(|o| {
                    [
                        o.win,
                        o.win_gammon,
                        o.win_backgammon,
                        o.lose,
                        o.lose_gammon,
                        o.lose_backgammon,
                    ]
                });
                grid = grid.child(
                    table::row(
                        SharedString::from(format!("imported-rollout-line-{}", line.label)),
                        row + 2,
                        p,
                    )
                    .gap(px(4.))
                    .bg(if is_leading { p.selected } else { p.surface })
                    .text_table()
                    .tabular_nums()
                    .child(
                        widths[0]
                            .apply(table::cell(1))
                            .font_weight(if is_leading {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if is_leading { p.accent } else { p.text })
                            .child(source_line(locale, &line.label)),
                    )
                    .child(
                        widths[1]
                            .apply(table::cell(2))
                            .text_right()
                            .text_color(p.muted)
                            .child(format_int(locale, i64::from(line.trials))),
                    )
                    .child(
                        widths[2]
                            .apply(table::cell(3))
                            .text_right()
                            .font_weight(if is_leading {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(p.text)
                            .child(eq),
                    )
                    .child(
                        widths[3]
                            .apply(table::cell(4))
                            .text_right()
                            .text_color(p.muted)
                            .child(err),
                    )
                    .children((0..6).map(|idx| {
                        widths[4 + idx]
                            .apply(table::cell(5 + idx))
                            .text_right()
                            .text_color(if idx % 3 == 0 { p.text } else { p.muted })
                            .child(
                                probs
                                    .map(|arr| format_percent(locale, arr[idx], 1))
                                    .unwrap_or_else(|| "—".to_owned()),
                            )
                    })),
                );
            }
            body = body.child(table::scroll("imported-rollout-comparison-scroll", grid));
        }
        for (ix, key) in ["settings", "outcomes", "firstRolls"]
            .into_iter()
            .enumerate()
        {
            let mut section = crate::ui::modal::dialog_card(p).gap(px(6.)).child(
                crate::ui::disclosure_toggle(key, label(locale, key), self.sections[ix]).on_click(
                    cx.listener(move |s, &next, _, cx| {
                        s.sections[ix] = next;
                        cx.notify();
                    }),
                ),
            );
            if self.sections[ix] {
                let values = match ix {
                    0 => settings(locale, detail),
                    1 => outcomes(locale, detail),
                    _ => first_rolls(locale, detail),
                };
                section = section.child(
                    div()
                        .pt(px(6.))
                        .border_t_1()
                        .border_color(p.border)
                        .when(ix > 0, |el| el.mono_font())
                        .tabular_nums()
                        .child(rows(values)),
                );
            }
            body = body.child(section);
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
