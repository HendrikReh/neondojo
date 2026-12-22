//! Actions shared by the three Positions inspectors.
use super::decision_search::DecisionFilterDraft;
use super::*;
use crate::{
    app_context::DesktopAppContext,
    i18n::format_domain_error,
    ui::modal::{ModalConfig, ModalSize, open_modal_dialog},
};
use gpui_kit::{
    AnyElement, SharedString, StatefulInteractiveElement, component::WindowExt,
    prelude::FluentBuilder,
};
use neondojo::{
    domain_error::DomainError, facade::BackendFacade, recurring_mistakes::MistakesQuery,
    similar_positions::SimilarHit,
};
use neondojo_i18n::{format_datetime_medium_local, format_decimal};

#[derive(Default, PartialEq)]
pub(super) struct Availability {
    active: bool,
    practice: bool,
    batch: bool,
    patterns: bool,
}

impl PositionsWorkspace {
    fn current<'a>(&self, cx: &'a App) -> Option<(&'a Position, &'a str)> {
        match self.active_sub_view {
            PositionsSubView::SavedPositions => self
                .saved_view
                .read(cx)
                .active_preview()
                .map(|h| (&h.position, "checker")),
            PositionsSubView::DecisionSearch => self
                .decisions_view
                .read(cx)
                .active_preview()
                .map(|h| (&h.position, h.kind.as_str())),
            PositionsSubView::SimilarPositions => self
                .similar_view
                .read(cx)
                .active_preview()
                .map(|h| (&h.position, "checker")),
        }
    }

    // Only invalidate the header when availability changes, never on every mouse move.
    pub(super) fn update_actions(&mut self, cx: &mut Context<Self>) {
        let current = self.current(cx);
        let decisions = self.decisions_view.read(cx);
        let next = Availability {
            active: current.is_some(),
            practice: if self.active_sub_view == PositionsSubView::DecisionSearch {
                decisions.active_preview().is_some_and(|h| h.practicable)
            } else {
                current.is_some_and(|(pos, _)| matches!(pos.dice.as_slice(), [1..=6, 1..=6]))
            },
            batch: match self.active_sub_view {
                PositionsSubView::SavedPositions => {
                    !self.saved_view.read(cx).selected_ids().is_empty()
                }
                PositionsSubView::DecisionSearch => !decisions.selected_keys().is_empty(),
                PositionsSubView::SimilarPositions => false,
            },
            patterns: decisions
                .applied_query
                .as_ref()
                .is_some_and(|q| !q.player.trim().is_empty()),
        };
        if self.controls != next {
            self.controls = next;
            cx.notify();
        }
    }

    pub(super) fn study_actions(
        &self,
        locale: Locale,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let button = |key: &'static str, action: &'static str| {
            let owner = cx.entity();
            ActionButton::new(key)
                .palette(p)
                .ghost()
                .label(I18n::t(locale, "position-browser", key))
                .on_click(move |_, window, cx| {
                    owner.update(cx, |ws, cx| ws.review_shortcut(action, window, cx))
                })
        };
        let pinned = self.pinned.is_some();
        div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(button("hideAnswers", "blind").toggle(self.blind))
            .child(
                button("practiceOne", "p")
                    .shortcut("P")
                    .disabled(!self.controls.practice),
            )
            .child(
                button(if pinned { "unpin" } else { "pin" }, "c")
                    .shortcut("C")
                    .toggle(pinned)
                    .disabled(!pinned && !self.controls.active),
            )
            .when(pinned, |el| {
                el.child(button("compare", "compare").disabled(!self.controls.active))
            })
            .child(button("reviewLog", "history").disabled(!self.controls.active || self.blind))
            .child(button("collections", "collections"))
            .when(
                self.active_sub_view == PositionsSubView::DecisionSearch && !self.blind,
                |el| {
                    el.child(
                        button("patterns", "patterns")
                            .tooltip(I18n::t(locale, "position-browser", "patternScope"))
                            .disabled(!self.controls.patterns),
                    )
                },
            )
            .when(self.controls.batch, |el| {
                el.child(button("analyzeSelection", "batch"))
            })
    }

    pub(crate) fn review_shortcut(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match key {
            "cmd-[" if self.active_sub_view == PositionsSubView::SimilarPositions => {
                self.select_sub_view(self.return_view, cx)
            }
            "blind" => {
                self.blind = !self.blind;
                self.saved_view
                    .update(cx, |v, cx| v.set_blind(self.blind, cx));
                self.decisions_view
                    .update(cx, |v, cx| v.set_blind(self.blind, cx));
                self.similar_view
                    .update(cx, |v, cx| v.set_blind(self.blind, cx));
                cx.notify();
            }
            "c" => {
                if self.pinned.take().is_none() {
                    self.pinned = self.current(cx).map(|(pos, _)| pos.clone());
                }
                cx.notify();
            }
            "compare" => {
                if let (Some(left), Some((right, _))) = (&self.pinned, self.current(cx)) {
                    comparison::compare(left.clone(), right.clone(), window, cx);
                }
            }
            "s" => {
                if let Some((pos, _)) = self.current(cx).filter(|(pos, _)| !pos.id.is_nil()) {
                    let name = match self.active_sub_view {
                        PositionsSubView::SavedPositions => self
                            .saved_view
                            .read(cx)
                            .active_preview()
                            .map(|h| h.display_name.clone()),
                        PositionsSubView::DecisionSearch => self
                            .decisions_view
                            .read(cx)
                            .active_preview()
                            .map(|h| h.players.join(" – ")),
                        PositionsSubView::SimilarPositions => self
                            .similar_view
                            .read(cx)
                            .active_preview()
                            .map(|h| h.match_name.clone()),
                    };
                    self.open_similar_for_position(pos.clone(), name.unwrap_or_default(), cx);
                }
            }
            "p" if self.active_sub_view == PositionsSubView::DecisionSearch => self
                .decisions_view
                .update(cx, |v, cx| v.practice_one(window, cx)),
            "p" => {
                let hit = if self.active_sub_view == PositionsSubView::SavedPositions {
                    self.saved_view
                        .read(cx)
                        .active_preview()
                        .map(|h| SimilarHit {
                            position: h.position.clone(),
                            match_name: h.display_name.clone(),
                            white: h.match_info.white.clone(),
                            black: h.match_info.black.clone(),
                            equity_loss: None,
                            distance: 0,
                        })
                } else {
                    self.similar_view.read(cx).active_preview().cloned()
                };
                if let Some(hit) = hit {
                    self.similar_view
                        .update(cx, |v, cx| v.practice_hits(vec![hit], window, cx));
                }
            }
            "batch" => {
                let ids = match self.active_sub_view {
                    PositionsSubView::SavedPositions => self.saved_view.read(cx).batch_ids(),
                    PositionsSubView::DecisionSearch => self.decisions_view.read(cx).batch_ids(),
                    PositionsSubView::SimilarPositions => return,
                };
                batch::open(ids, cx.entity(), window, cx);
            }
            "history" if !self.blind => {
                if let Some((pos, kind)) = self.current(cx) {
                    history(pos.clone(), kind.to_owned(), cx.entity(), window, cx);
                }
            }
            "collections" => collections(cx.entity(), window, cx),
            "patterns" if !self.blind => patterns(self.decisions_view.clone(), window, cx),
            _ => {}
        }
    }
}

struct Inspector<T, F> {
    result: Option<Result<T, String>>,
    body: F,
    task: Option<Task<()>>,
}

impl<T: 'static, F: Fn(&T, Locale, NeonPalette) -> AnyElement + 'static> Render
    for Inspector<T, F>
{
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let palette = NeonTheme::current_palette(cx);
        div()
            .id("positions-inspector")
            .text_color(palette.text)
            .max_h(px(f32::from(window.viewport_size().height) * 0.65))
            .overflow_y_scroll()
            .child(match &self.result {
                Some(Ok(value)) => (self.body)(value, locale, palette),
                Some(Err(message)) => div().child(message.clone()).into_any_element(),
                None => div()
                    .child(I18n::t(locale, "position-browser", "loading"))
                    .into_any_element(),
            })
    }
}

fn inspect<
    T: Send + Unpin + 'static,
    Fut: Future<Output = Result<T, DomainError>> + Send + 'static,
>(
    title: &'static str,
    window: &mut Window,
    cx: &mut App,
    read: impl FnOnce(BackendFacade) -> Fut + Send + 'static,
    body: impl Fn(&T, Locale, NeonPalette) -> AnyElement + 'static,
) {
    let Some(facade) = cx
        .try_global::<DesktopAppContext>()
        .and_then(|c| c.facade())
    else {
        return;
    };
    let Some(task) = spawn_facade_read(cx, move || read(facade)) else {
        return;
    };
    let locale = current_locale(cx);
    let dialog = cx.new(|cx| Inspector {
        result: None,
        body,
        task: Some(cx.spawn(async move |this, cx| {
            let result = match task.await {
                Ok(r) => r.map_err(|e| format_domain_error(locale, &e)),
                Err(_) => Err(I18n::t(locale, "app", "error.invalidResponse").to_owned()),
            };
            let _ = this.update(cx, |view: &mut Inspector<T, _>, cx| {
                view.result = Some(result);
                view.task = None;
                cx.notify();
            });
        })),
    });
    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(I18n::t(locale, "position-browser", title)).size(ModalSize::Wide),
        move |_, _| dialog.clone().into_any_element(),
        None::<fn(&mut Window, &mut App) -> AnyElement>,
        None,
    );
}

fn history(
    pos: Position,
    kind: String,
    owner: Entity<PositionsWorkspace>,
    window: &mut Window,
    cx: &mut App,
) {
    let id = pos.id;
    inspect(
        "reviewLog",
        window,
        cx,
        move |facade| async move { facade.decision_history(pos, kind).await },
        move |history, locale, p| {
            let pb = |key| I18n::t(locale, "position-browser", key);
            let mut out = div().v_flex().gap(px(8.));
            if let Some(h) = history {
                let c = &h.card;
                let number = |x: Option<f64>| {
                    x.map(|v| format_decimal(locale, v, 1, 2))
                        .unwrap_or_else(|| "—".into())
                };
                out = out
                    .child(format!(
                        "{} {} · {} {}",
                        pb("reviewCount"),
                        c.review_count,
                        pb("dueDate"),
                        format_datetime_medium_local(locale, c.due_at)
                    ))
                    .child(format!(
                        "{} {} · {} {}",
                        pb("stability"),
                        number(c.stability),
                        pb("difficulty"),
                        number(c.difficulty)
                    ));
                if let Some(last) = c.last_review {
                    out = out.child(format!(
                        "{} {}",
                        pb("lastReview"),
                        format_datetime_medium_local(locale, last)
                    ));
                }
                if !h.ratings.is_empty() {
                    out = out.child(
                        div()
                            .text_meta()
                            .text_color(p.muted)
                            .child(pb("recentRatings")),
                    );
                }
                for (at, rating) in &h.ratings {
                    let key = match rating.as_str() {
                        "again" => "again",
                        "hard" => "hard",
                        "good" => "good",
                        "easy" => "easy",
                        _ => continue,
                    };
                    out = out.child(format!(
                        "{} · {}",
                        format_datetime_medium_local(locale, *at),
                        I18n::t(locale, "learning", key)
                    ));
                }
                if matches!(c.kind.as_str(), "cube_offer" | "cube_response") {
                    let card = c.id;
                    out = out.child(
                        ActionButton::new("score-variants")
                            .label(pb("scoreVariants"))
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                crate::workspaces::study::StudyWorkspace::score_variants_for_card(
                                    card, window, cx,
                                )
                            }),
                    );
                }
            } else {
                out = out.child(pb("noSchedule"));
            }
            let owner = owner.clone();
            out.when(!id.is_nil(), |el| {
                el.child(
                    ActionButton::new("score-copy")
                        .label(pb("scoreCopy"))
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            owner
                                .read(cx)
                                .saved_view
                                .clone()
                                .update(cx, |v, cx| v.open_position_editor(Some(id), window, cx))
                        }),
                )
            })
            .into_any_element()
        },
    );
}

fn collections(owner: Entity<PositionsWorkspace>, window: &mut Window, cx: &mut App) {
    inspect(
        "collections",
        window,
        cx,
        |facade| async move {
            tokio::try_join!(
                facade.list_saved_searches(),
                facade.list_saved_decision_searches()
            )
        },
        move |(saved, decisions), locale, p| {
            let mut list = div().v_flex().gap(px(6.)).child(I18n::t(
                locale,
                "position-browser",
                "collectionsHint",
            ));
            for filter in saved {
                let owner = owner.clone();
                let filter = saved_positions::clone_saved_filter(filter);
                let id = filter.id;
                list = list.child(
                    ActionButton::new(SharedString::from(format!("collection-{id}")))
                        .palette(p)
                        .label(format!(
                            "{} · {}",
                            I18n::t(locale, "workspace", "saved"),
                            filter.name
                        ))
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            owner.update(cx, |ws, cx| {
                                ws.select_sub_view(PositionsSubView::SavedPositions, cx);
                                ws.saved_view.update(cx, |v, cx| {
                                    if let Some(old) =
                                        v.saved_searches.items.iter_mut().find(|f| f.id == id)
                                    {
                                        *old = saved_positions::clone_saved_filter(&filter);
                                    } else {
                                        v.saved_searches
                                            .items
                                            .push(saved_positions::clone_saved_filter(&filter));
                                    }
                                    v.choose_saved_search(Some(id), window, cx);
                                });
                            });
                        }),
                );
            }
            for filter in decisions {
                let owner = owner.clone();
                let filter = filter.clone();
                list = list.child(
                    ActionButton::new(SharedString::from(format!("decisions-{}", filter.id)))
                        .palette(p)
                        .label(format!(
                            "{} · {}",
                            I18n::t(locale, "workspace", "all"),
                            filter.name
                        ))
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            owner.update(cx, |ws, cx| {
                                ws.select_sub_view(PositionsSubView::DecisionSearch, cx);
                                ws.decisions_view
                                    .update(cx, |v, cx| v.apply_saved_search(&filter, window, cx));
                            });
                        }),
                );
            }
            list.into_any_element()
        },
    );
}

fn patterns(owner: Entity<DecisionSearchView>, window: &mut Window, cx: &mut App) {
    let view = owner.read(cx);
    let Some(draft) = view.applied_query.as_ref().filter(|q| !q.player.is_empty()) else {
        return;
    };
    let Some(query) = draft.to_query(view.error_thresholds().error, view.direction, 1, 1) else {
        return;
    };
    let min_loss = query.min_loss.unwrap_or(0.).max(0.);
    let base = DecisionFilterDraft {
        player: draft.player.clone(),
        database_id: draft.database_id,
        min_loss: Some(min_loss.to_string()),
        independent_only: draft.independent_only,
        ..Default::default()
    };
    let scope = MistakesQuery {
        player: query.player,
        database_id: query.database_id,
        min_loss: Some(min_loss),
        independent_only: query.independent_only,
        ..Default::default()
    };
    inspect(
        "patterns",
        window,
        cx,
        move |f| async move { f.list_recurring_mistakes(scope).await },
        move |data, locale, p| {
            let pb = |key| I18n::t(locale, "position-browser", key);
            let mut list = div()
                .v_flex()
                .gap(px(6.))
                .child(pb("patternScope"))
                .child(format!(
                    "{} · ≥ {} · {}/{} {}",
                    base.player,
                    format_decimal(locale, min_loss, 3, 3),
                    data.analyzed_matches,
                    data.player_matches,
                    pb("matchesAnalyzed")
                ))
                .child(pb("patternHeadings"));
            if data.groups.is_empty() {
                list = list.child(I18n::t(locale, "decision-search", "empty"));
            }
            for (i, g) in data.groups.iter().enumerate() {
                let owner = owner.clone();
                let filter = DecisionFilterDraft {
                    game_plan: Some(g.game_plan),
                    mistake_kind: Some(g.mistake_kind),
                    ..base.clone()
                };
                let label = format!(
                    "{} · {}     {} / {}   Σ {}",
                    game_plan_label(locale, g.game_plan),
                    mistake_kind_label(locale, g.mistake_kind),
                    g.count,
                    g.match_count,
                    format_decimal(locale, g.total_loss, 3, 3)
                );
                list = list.child(
                    ActionButton::new(("pattern", i))
                        .label(label)
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            owner.update(cx, |v, cx| v.apply_pattern(filter.clone(), window, cx));
                        }),
                );
            }
            list.into_any_element()
        },
    );
}
