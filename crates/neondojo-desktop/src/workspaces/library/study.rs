//! On-demand summaries and study actions for the Match Database.
use super::state::{
    format_library_analysis_status, format_match_luck_pair, format_pr, review_label,
};
use super::*;
use crate::{
    theme::{NeonPalette, NeonTypographyExt},
    ui::action_button::ActionButton,
};
use gpui_kit::{StatefulInteractiveElement, component::input::Input};
use neondojo::learning::{SaveSuggestions, SuggestionQuery};

impl LibraryWorkspace {
    pub(super) fn toggle_insights(&mut self, cx: &mut Context<Self>) {
        if self.insights.take().is_some() || self.insights_task.is_some() {
            self.insights_task = None;
            cx.notify();
            return;
        }
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let query = self.applied_filters.to_library_query(
            self.selected_database_id,
            &self.sort,
            self.direction,
            1,
            self.page_size,
        );
        let epoch = self.matches_epoch;
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.insights_task = Some(TokioBridge::read(cx, move || async move {
            let _ = tx.send(facade.library_insights(query).await);
        }));
        cx.spawn(async move |this, cx| {
            let Ok(result) = rx.await else { return };
            let _ = this.update(cx, |ws, cx| {
                if epoch == ws.matches_epoch && ws.insights_task.is_some() {
                    ws.insights_task = None;
                    ws.insights =
                        Some(result.map_err(|e| format_domain_error(current_locale(cx), &e)));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_insights(&self, p: NeonPalette, locale: Locale) -> gpui_kit::Div {
        let t = |key| I18n::t(locale, "library", key);
        let root = div()
            .h_flex()
            .flex_wrap()
            .gap(px(12.))
            .p(px(8.))
            .rounded(px(6.))
            .bg(p.surface_alt)
            .text_meta()
            .text_color(p.text);
        let summary = match &self.insights {
            Some(Ok(s)) => s,
            Some(Err(e)) => return root.child(div().text_color(p.danger_text).child(e.clone())),
            None => return root.child(t("loading")),
        };
        let chart = |title: String, data: &[(String, i64)], scale: i64| {
            div()
                .v_flex()
                .min_w(px(190.))
                .flex_1()
                .gap(px(3.))
                .child(div().text_label().child(title))
                .children(data.iter().map(|(label, value)| {
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().flex_1().truncate().child(label.clone()))
                        .child(
                            div().w(px(52.)).h(px(4.)).bg(p.border).child(
                                div()
                                    .h_full()
                                    .bg(p.accent)
                                    .w(px(52. * *value as f32 / scale.max(1) as f32)),
                            ),
                        )
                        .child(div().tabular_nums().child(value.to_string()))
                }))
        };
        let coverage = [
            (t("completed").into(), summary.completed),
            (t("importedFile").into(), summary.imported),
            (t("partial").into(), summary.partial),
            (
                t("remainingStatus").into(),
                summary.total - summary.completed - summary.imported - summary.partial,
            ),
        ];
        let trend_max = summary.months.iter().map(|v| v.1).max().unwrap_or(1);
        let top = summary.players.first().map_or(1, |v| v.1);
        root.child(chart(
            format!("{} · {}", t("analysis"), summary.total),
            &coverage,
            summary.total,
        ))
        .child(chart(
            t("monthlyImports").into(),
            &summary.months,
            trend_max,
        ))
        .child(chart(
            t(if self.applied_filters.scoped() {
                "topOpponents"
            } else {
                "topPlayers"
            })
            .into(),
            &summary.players,
            top,
        ))
    }

    pub(super) fn render_selected(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let t = |key| I18n::t(locale, "library", key);
        let owner = cx.entity();
        let items = self.selection.items();
        let mut list = div()
            .id("library-selected-list")
            .v_flex()
            .max_h(px(150.))
            .overflow_y_scroll();
        for m in items {
            let number = m.match_no;
            let name = format!("#{number} · {} — {}", m.white, m.black);
            let pr = |value, manual: Option<f64>| {
                if state::can_show_match_pr(m) {
                    format!(
                        "{}{}",
                        format_pr(value, locale),
                        if manual.is_some() { "*" } else { "" }
                    )
                } else {
                    "—".to_string()
                }
            };
            let score = m
                .white_score
                .zip(m.black_score)
                .map(|(w, b)| format!("{w}–{b}"))
                .unwrap_or_else(|| "—".into());
            let status = format_library_analysis_status(m.analysis_status.as_deref(), locale);
            let luck = format_match_luck_pair(m.white_net_luck, m.black_net_luck, locale);
            let profile = m.pr_profile.as_deref().unwrap_or("—");
            let mut info = format!(
                "{score} · PR {} / {} · {} {luck} · {status} · {profile} · {} · {}",
                pr(m.white_pr, m.white_pr_override),
                pr(m.black_pr, m.black_pr_override),
                t("luckLabel"),
                review_label(m.review_state, locale),
                m.tags.join(", ")
            );
            if let Some(label) = self.comparison.label(m, locale) {
                info.push('\n');
                info.push_str(label);
            }
            let event = row_open_event(m);
            list = list.child(
                div()
                    .h_flex()
                    .gap(px(6.))
                    .items_center()
                    .py(px(3.))
                    .border_b_1()
                    .border_color(p.border)
                    .child(self.match_row_checkbox(
                        SharedString::from(format!("selected-{}", m.id)),
                        m,
                        locale,
                        &owner,
                    ))
                    .child(
                        gpui_kit::base::Button::new(SharedString::from(format!(
                            "open-selected-{}",
                            m.id
                        )))
                        .cursor_pointer()
                        .text_color(p.accent)
                        .child(name)
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone()))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .tabular_nums()
                            .whitespace_normal()
                            .child(info),
                    ),
            );
        }
        let eligible = items.iter().all(can_analyze_match) && self.facade.is_some();
        let root = div()
            .v_flex()
            .gap(px(5.))
            .p(px(6.))
            .bg(p.surface_alt)
            .text_meta()
            .text_color(p.text)
            .child(list)
            .when(eligible, |el| {
                el.child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .items_center()
                        .child(self.review_buttons(items, "selection", p, locale, cx))
                        .when(items.iter().any(|m| m.analysis_id.is_some()), |el| {
                            el.child(
                                ActionButton::new("library-compare-losses")
                                    .label(t(if self.comparison.busy() {
                                        "stopBatch"
                                    } else {
                                        "compareLosses"
                                    }))
                                    .palette(p)
                                    .on_click(cx.listener(|ws, _, _, cx| ws.compare_losses(cx))),
                            )
                        }),
                )
            })
            .when(!self.selection.can_copy(), |el| {
                el.child(t("restrictedSelection"))
            })
            .when(!self.selection.can_export(), |el| {
                el.child(t("exportCapHelp"))
            });
        root.child(
            div()
                .h_flex()
                .flex_wrap()
                .gap(px(6.))
                .items_center()
                .child(
                    div().w(px(190.)).child(
                        Input::new(&self.deck_name)
                            .id("library-deck-name")
                            .aria_label(t("deckName")),
                    ),
                )
                .child(
                    ActionButton::new("library-create-study-deck")
                        .label(t(if self.deck_busy {
                            "preparing"
                        } else {
                            "createStudyDeck"
                        }))
                        .palette(p)
                        .disabled(!eligible || self.deck_busy)
                        .on_click(cx.listener(|ws, _, _, cx| ws.create_study_deck(cx))),
                )
                .child(
                    div()
                        .flex_1()
                        .whitespace_normal()
                        .text_color(p.muted)
                        .child(t("studyDeckHelp")),
                ),
        )
    }

    fn create_study_deck(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let locale = current_locale(cx);
        let name = self.deck_name.read(cx).value().trim().to_owned();
        if self.deck_busy || self.selection.is_empty() {
            return;
        }
        if name.is_empty() {
            self.action_notice = Some(I18n::t(locale, "library", "deckName").into());
            cx.notify();
            return;
        }
        let ids = self
            .selection
            .items()
            .iter()
            .map(|m| m.id)
            .collect::<Vec<_>>();
        self.deck_busy = true;
        self.action_notice = None;
        cx.notify();
        let task = TokioBridge::write(cx, move || async move {
            let deck = facade.create_deck(name).await?;
            let mut added = 0;
            let mut skipped = 0;
            let mut failures = Vec::new();
            for id in ids {
                let result = async {
                    let preview = facade
                        .suggest_cards(
                            deck.id,
                            SuggestionQuery {
                                match_id: id,
                                player: None,
                                min_loss: 0.04,
                            },
                        )
                        .await?;
                    let decisions = preview
                        .items
                        .into_iter()
                        .filter(|x| !x.in_deck)
                        .map(|x| x.reference)
                        .collect::<Vec<_>>();
                    if decisions.is_empty() {
                        return Ok(0);
                    }
                    facade
                        .save_suggested_cards(
                            deck.id,
                            SaveSuggestions {
                                match_id: id,
                                decisions,
                            },
                        )
                        .await
                        .map(|result| result.added)
                }
                .await;
                match result {
                    Ok(0) => skipped += 1,
                    Ok(n) => added += n,
                    Err(error) => failures.push(format_domain_error(locale, &error)),
                }
            }
            Ok::<_, neondojo::domain_error::DomainError>((deck.name, added, skipped, failures))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |ws, cx| {
                ws.deck_busy = false;
                ws.action_notice = Some(match result {
                    Ok(Ok((name, added, skipped, failures))) => {
                        cx.emit(WorkspaceEvent::LibraryMutated {
                            changed: ChangedMatches::None,
                        });
                        let t = |key| I18n::t(locale, "library", key);
                        format!(
                            "{name} · {added} {} · {skipped} {} · {} {} {}",
                            t("cardsAdded"),
                            t("skippedMatches"),
                            failures.len(),
                            t("failed"),
                            failures.first().cloned().unwrap_or_default()
                        )
                    }
                    Ok(Err(e)) => format_domain_error(locale, &e),
                    Err(e) => e.to_string(),
                });
                cx.notify();
            });
        })
        .detach();
    }
}
