//! Direct selection of saved analyses in the checker and statistics comparisons.
use super::AnalysisWorkspace;
use crate::{
    i18n::current_locale, theme::NeonTypographyExt, ui::searchable_select::searchable_select,
};
use gpui_kit::{
    Context, Div, ParentElement, SharedString, Styled, Window,
    base::StyledExt,
    component::{radio::RadioGroup, searchable_list::SearchableListItem},
    div, px,
};
use neondojo::analysis_catalog::AnalysisCatalogEntry;
use neondojo_i18n::{I18n, format_datetime_short_local};
use std::collections::HashMap;

#[derive(Clone, Hash)]
struct AnalysisChoice {
    id: String,
    label: SharedString,
}

impl SearchableListItem for AnalysisChoice {
    type Value = String;
    fn title(&self) -> SharedString {
        self.label.clone()
    }
    fn value(&self) -> &String {
        &self.id
    }
}

pub(super) fn comparison_picker(
    id: &'static str,
    slot_label: &'static str,
    entries: &[&AnalysisCatalogEntry],
    selected: Option<&str>,
    on_pick: impl Fn(&mut AnalysisWorkspace, String, &mut Window, &mut Context<AnalysisWorkspace>)
    + 'static,
    window: &mut Window,
    cx: &mut Context<AnalysisWorkspace>,
) -> Div {
    let locale = current_locale(cx);
    let mut group = div()
        .v_flex()
        .min_w_0()
        .gap(px(2.))
        .child(div().text_meta().child(slot_label));
    if entries.is_empty() {
        return group.child("—");
    }
    let mut counts = HashMap::new();
    for entry in entries {
        *counts
            .entry((&entry.engine, &entry.depth))
            .or_insert(0usize) += 1;
    }
    let choices: Vec<_> = entries
        .iter()
        .map(|entry| {
            let clean_engine = crate::review::clean_engine_label(&entry.engine);
            let mut label = format!("{clean_engine} · {}", entry.depth.as_deref().unwrap_or("—"));
            if counts[&(&entry.engine, &entry.depth)] > 1 {
                let scope = if entry.scope == "game" {
                    I18n::format(
                        locale,
                        "analysis-catalog",
                        "game",
                        &[(
                            "number",
                            entry
                                .game_no
                                .map_or_else(|| "—".into(), |n| n.to_string())
                                .into(),
                        )],
                    )
                } else {
                    I18n::t(locale, "analysis-catalog", &entry.scope).to_owned()
                };
                label = format!(
                    "{label} · {scope} · {} ({})",
                    format_datetime_short_local(locale, entry.created_at),
                    entry.id
                );
            }
            AnalysisChoice {
                id: entry.id.clone(),
                label: label.into(),
            }
        })
        .collect();
    if choices.len() <= 4 {
        let selected_index = choices
            .iter()
            .position(|choice| Some(choice.id.as_str()) == selected);
        group = group.child(
            RadioGroup::vertical(id)
                .selected_index(selected_index)
                .children(choices.iter().map(|choice| choice.title()))
                .on_change(cx.listener(move |ws, &index: &usize, window, cx| {
                    on_pick(ws, choices[index].id.clone(), window, cx);
                })),
        );
    } else {
        group = group.child(
            searchable_select(
                id,
                choices,
                selected.map(str::to_owned),
                on_pick,
                window,
                cx,
            )
            .accessibility_label(format!(
                "{} · {slot_label}",
                I18n::t(locale, "analysis-catalog", "compare")
            ))
            .placeholder(I18n::t(locale, "analysis-catalog", "analysis"))
            .search_placeholder(I18n::t(locale, "analysis-catalog", "searchAnalyses"))
            .w(px(208.))
            .menu_width(px(440.)),
        );
    }
    group
}
