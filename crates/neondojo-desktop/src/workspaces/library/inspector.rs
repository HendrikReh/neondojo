//! Toggleable, resizable right-hand Match Quick Inspector pane for the Match Library.
//!
//! Displays the focused row's metadata, full comment & tags, `pr_profile`,
//! stored White/Black net luck, game-by-game score breakdown (`facade.match_games`),
//! import warning details (`facade.match_import_warnings`), and one-click actions
//! without losing table scroll position.

use crate::events::WorkspaceEvent;
use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::icons::ActionIconName;
use crate::ui::tags::{tag_badge, tag_color};
use crate::workspaces::library::LibraryWorkspace;
use crate::workspaces::library::import_panel::render_import_warning_list;
use crate::workspaces::library::state::{
    can_analyze_match, can_show_match_pr, clone_database_match, database_display_name,
    format_library_analysis_status, format_luck, format_match_date, format_play_mode, format_pr,
    format_utc_date, resumable_session_id,
};
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, base::StyledExt, div,
    prelude::FluentBuilder, px,
};
use neondojo::databases::DatabaseMatch;
use neondojo_i18n::{I18n, Locale, Param};
use uuid::Uuid;

pub(super) fn complete(s: &neondojo::analysis_statistics::catalog::CatalogAnalysisSummary) -> bool {
    s.total_games > 0
        && s.total_games == s.completed_games
        && s.total_moves == s.analyzed_moves
        && s.players.iter().all(|p| p.unavailable == 0)
}

impl LibraryWorkspace {
    pub(super) fn review_buttons(
        &self,
        rows: &[DatabaseMatch],
        prefix: &str,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        use neondojo::databases::{MatchEditTarget, ReviewState::*};
        let targets = rows.iter().map(MatchEditTarget::from).collect::<Vec<_>>();
        let mut bar = div()
            .h_flex()
            .items_center()
            .gap(px(4.))
            .flex_wrap()
            .text_meta();
        for state in [New, Reviewing, Reviewed, Revisit] {
            let targets = targets.clone();
            let active = rows.iter().all(|m| m.review_state == state);
            bar = bar.child(
                gpui_kit::base::Button::new(SharedString::from(format!(
                    "library-{prefix}-{}",
                    state.key()
                )))
                .px(px(5.))
                .py(px(3.))
                .rounded(px(4.))
                .tab_index(0)
                .cursor_pointer()
                .text_color(if active { p.accent } else { p.muted })
                .bg(if active { p.selected } else { p.surface_alt })
                .child(super::state::review_label(state, locale))
                .on_click(cx.listener(move |ws, _, _, cx| {
                    if !active {
                        ws.set_review_state(targets.clone(), state, cx)
                    }
                })),
            );
        }
        bar
    }

    pub(super) fn render_match_inspector(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity();
        let focused = self.focused_match().map(clone_database_match);

        let header = div()
            .h_flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .pb(px(8.0))
            .border_b_1()
            .border_color(p.border)
            .child(
                div()
                    .text_panel()
                    .text_color(p.text)
                    .truncate()
                    .child(I18n::t(locale, "library", "matchInspector")),
            )
            .child({
                let ent = entity.clone();
                ActionButton::new("library-inspector-close-btn")
                    .icon(ActionIconName::Close)
                    .tooltip(I18n::t(locale, "library", "close"))
                    .variant(ActionButtonVariant::Ghost)
                    .dense_nav()
                    .palette(p)
                    .on_click(move |_, _, cx| {
                        ent.update(cx, |this, cx| this.set_inspector_open(false, cx));
                    })
            });

        let body = match focused {
            None => div()
                .flex_1()
                .v_flex()
                .items_center()
                .justify_center()
                .p(px(16.0))
                .child(div().text_body().text_color(p.muted).child(I18n::t(
                    locale,
                    "library",
                    "inspectorSelectMatch",
                )))
                .into_any_element(),
            Some(m) => self
                .render_inspector_details(&m, p, locale, cx)
                .into_any_element(),
        };

        div()
            .id("library-match-inspector")
            .test_support()
            .v_flex()
            .w(px(self.inspector_width))
            .flex_shrink_0()
            .h_full()
            .min_h(px(0.0))
            .bg(p.surface_alt)
            .border_l_1()
            .border_color(p.border)
            .p(px(12.0))
            .gap(px(10.0))
            .child(header)
            .child(body)
    }

    fn render_inspector_details(
        &self,
        m: &DatabaseMatch,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity();
        let db_name = self
            .databases
            .iter()
            .find(|d| d.id == m.database_id)
            .map(|d| database_display_name(d, locale))
            .unwrap_or_else(|| "—".to_string());
        let resume_session = resumable_session_id(m);
        let can_analyze = can_analyze_match(m) && self.facade.is_some();
        let show_pr = can_show_match_pr(m);

        let length_label = if m.match_length > 0 {
            I18n::format(
                locale,
                "library",
                "pointsShort",
                &[("count", Param::from(m.match_length as i64))],
            )
        } else {
            I18n::t(locale, "library", "money").to_string()
        };
        let score_label = match (m.white_score, m.black_score) {
            (Some(w), Some(b)) => format!("{w}–{b}"),
            _ => "—".to_string(),
        };
        let status_label = format_library_analysis_status(m.analysis_status.as_deref(), locale);
        let match_id = m.id;
        let has_luck = m.white_net_luck.is_some() || m.black_net_luck.is_some();

        let actions_bar = div()
            .h_flex()
            .flex_wrap()
            .gap(px(6.0))
            .when_some(resume_session, |bar, session_id| {
                let ent = entity.clone();
                bar.child(
                    ActionButton::new("library-inspector-resume-btn")
                        .icon(ActionIconName::Resume)
                        .label(I18n::t(locale, "library", "resumePlay"))
                        .primary()
                        .palette(p)
                        .on_click(move |_, _, cx| {
                            ent.update(cx, |this, cx| this.emit_resume_play(session_id, cx));
                        }),
                )
            })
            .when(resume_session.is_none(), |bar| {
                let m_open = clone_database_match(m);
                let ent = entity.clone();
                bar.child(
                    ActionButton::new("library-inspector-open-btn")
                        .icon(ActionIconName::Open)
                        .label(I18n::t(locale, "workspace", "openMatch"))
                        .primary()
                        .palette(p)
                        .on_click(move |_, _, cx| {
                            ent.update(cx, |this, cx| this.open_library_match(&m_open, cx));
                        }),
                )
            })
            .child({
                let m_edit = clone_database_match(m);
                let ent = entity.clone();
                ActionButton::new("library-inspector-edit-btn")
                    .icon(ActionIconName::Edit)
                    .label(I18n::t(locale, "library", "editMatch"))
                    .disabled(self.facade.is_none() || !m.source_available)
                    .palette(p)
                    .on_click(move |_, window, cx| {
                        let target = clone_database_match(&m_edit);
                        ent.update(cx, |this, cx| {
                            this.open_match_editor_for_matches(vec![target], window, cx);
                        });
                    })
            })
            .child({
                let m_analyze = clone_database_match(m);
                let ent = entity.clone();
                ActionButton::new("library-inspector-analyze-btn")
                    .icon(ActionIconName::Analysis)
                    .label(I18n::t(locale, "library", "analyze"))
                    .disabled(!can_analyze)
                    .palette(p)
                    .on_click(move |_, window, cx| {
                        let target = clone_database_match(&m_analyze);
                        ent.update(cx, |this, cx| {
                            this.open_bulk_analysis_modal(vec![target], 0, window, cx);
                        });
                    })
            })
            .when(m.study_report_id.is_some(), |bar| {
                let ent = entity.clone();
                bar.child(
                    ActionButton::new("library-inspector-report-btn")
                        .icon(ActionIconName::Cards)
                        .label(I18n::t(locale, "library", "studyReport"))
                        .palette(p)
                        .on_click(move |_, _, cx| {
                            ent.update(cx, |_, cx| {
                                cx.emit(WorkspaceEvent::OpenStudyReport { match_id });
                            });
                        }),
                )
            });

        let player_row = |id_suffix: &'static str,
                          side_label: &'static str,
                          name: &str,
                          player_id: Option<Uuid>,
                          pr: Option<f64>,
                          pr_override: Option<f64>,
                          luck: Option<f64>| {
            let ent = entity.clone();
            let name_owned = name.to_string();
            let clickable = !name.trim().is_empty();
            let pr_str = if show_pr {
                format_pr(pr, locale)
            } else {
                "—".to_string()
            };
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(6.0))
                .bg(p.surface)
                .border_1()
                .border_color(p.border)
                .child(
                    div()
                        .v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(1.0))
                        .child(div().text_micro().text_color(p.muted).child(side_label))
                        .child(if clickable {
                            gpui_kit::base::Button::new(SharedString::from(format!(
                                "library-inspector-player-{id_suffix}"
                            )))
                            .justify_start()
                            .cursor_pointer()
                            .text_label()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.accent)
                            .hover(move |s| s.text_color(p.accent_hover))
                            .on_click(move |_, _, cx| {
                                let name = name_owned.clone();
                                ent.update(cx, |this, cx| {
                                    this.open_player_profile(player_id, name, cx);
                                });
                            })
                            .child(div().truncate().child(name.to_string()))
                            .into_any_element()
                        } else {
                            div()
                                .text_label()
                                .text_color(p.muted)
                                .child("—")
                                .into_any_element()
                        }),
                )
                .child(
                    div()
                        .v_flex()
                        .items_end()
                        .flex_shrink_0()
                        .gap(px(1.0))
                        .child(
                            div()
                                .text_label()
                                .tabular_nums()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if pr_override.is_some() && show_pr {
                                    p.accent
                                } else {
                                    p.text
                                })
                                .child(format!("PR {pr_str}")),
                        )
                        .when_some(luck.filter(|v| v.is_finite()), |el, val| {
                            el.child(
                                div()
                                    .text_micro()
                                    .tabular_nums()
                                    .text_color(if val > 0.05 {
                                        p.success_text
                                    } else if val < -0.05 {
                                        p.danger_text
                                    } else {
                                        p.muted
                                    })
                                    .child(format!(
                                        "{} {}",
                                        I18n::t(locale, "library", "netLuck"),
                                        format_luck(Some(val), locale)
                                    )),
                            )
                        }),
                )
        };

        let meta_row = |label: &'static str, value: String| {
            div()
                .h_flex()
                .items_baseline()
                .justify_between()
                .gap(px(8.0))
                .child(div().text_meta().text_color(p.muted).child(label))
                .child(
                    div()
                        .text_meta()
                        .tabular_nums()
                        .text_color(p.text)
                        .truncate()
                        .child(value),
                )
        };

        let mut meta_card = div()
            .v_flex()
            .gap(px(4.0))
            .p(px(8.0))
            .rounded(px(6.0))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .child(meta_row(I18n::t(locale, "library", "database"), db_name))
            .child(meta_row(I18n::t(locale, "library", "length"), length_label))
            .child(meta_row(I18n::t(locale, "library", "result"), score_label))
            .child(meta_row(
                I18n::t(locale, "library", "analysis"),
                status_label.to_string(),
            ));

        if let Some(profile) = m.pr_profile.as_deref().filter(|s| !s.trim().is_empty()) {
            meta_card = meta_card.child(meta_row(
                I18n::t(locale, "library", "analysisEngine"),
                profile.to_string(),
            ));
        }
        meta_card = meta_card
            .child(meta_row(
                I18n::t(locale, "library", "played"),
                format_match_date(m.played_on),
            ))
            .child(meta_row(
                I18n::t(locale, "library", "imported"),
                format_utc_date(m.created_at),
            ))
            .child(meta_row(
                I18n::t(locale, "library", "format"),
                m.format.to_uppercase(),
            ))
            .child(meta_row(
                I18n::t(locale, "library", "games"),
                m.game_count.to_string(),
            ))
            .child(meta_row(
                I18n::t(locale, "workspace", "positions"),
                m.position_count.to_string(),
            ));
        if let Some(mode) = m.play_mode {
            meta_card = meta_card.child(meta_row(
                I18n::t(locale, "play-mode", "mode"),
                format_play_mode(mode, m.play_assisted, locale),
            ));
        }
        if let Some(t) = m.tournament.as_deref().filter(|s| !s.trim().is_empty()) {
            meta_card = meta_card.child(meta_row(
                I18n::t(locale, "library", "tournament"),
                t.to_string(),
            ));
        }
        if let Some(r) = m.round.as_deref().filter(|s| !s.trim().is_empty()) {
            meta_card =
                meta_card.child(meta_row(I18n::t(locale, "library", "round"), r.to_string()));
        }
        if let Some(place) = m.place.as_deref().filter(|s| !s.trim().is_empty()) {
            meta_card = meta_card.child(meta_row(
                I18n::t(locale, "library", "place"),
                place.to_string(),
            ));
        }
        if has_luck {
            meta_card = meta_card.child(meta_row(
                I18n::t(locale, "library", "netLuck"),
                format!(
                    "{} / {}",
                    format_luck(m.white_net_luck, locale),
                    format_luck(m.black_net_luck, locale)
                ),
            ));
        }

        let t = |key| I18n::t(locale, "library", key);
        let decimal = |v| neondojo_i18n::format_decimal(locale, v, 3, 3);
        let stats = self.details.stats.as_ref();
        let mut analysis = div().v_flex().gap(px(4.)).text_meta().text_color(p.text);
        for error in &self.details.errors {
            analysis = analysis.child(
                div()
                    .text_color(p.danger_text)
                    .whitespace_normal()
                    .child(error.clone()),
            );
        }
        if let Some(summary) = stats.and_then(|s| s.summary.as_ref()) {
            let source = if m
                .analysis_id
                .as_deref()
                .is_some_and(|id| id.starts_with("imported:"))
            {
                t("importedFile")
            } else {
                t("localSource")
            };
            let depth = summary
                .recorded_depth
                .clone()
                .or_else(|| summary.plies.map(|p| format!("{p}-ply")))
                .unwrap_or_else(|| "—".into());
            analysis = analysis
                .child(format!("{source} · {} · {depth}", summary.engine))
                .child(format!(
                    "{} {}/{} · {} {}/{}",
                    t("games"),
                    summary.completed_games,
                    summary.total_games,
                    t("coverageMoves"),
                    summary.analyzed_moves,
                    summary.total_moves
                ));
            if complete(summary)
                && i64::from(summary.total_games) == m.game_count
                && !stats.is_some_and(|s| s.needs_cube_rule_reanalysis)
            {
                for (i, key) in ["white", "black"].into_iter().enumerate() {
                    let player = &summary.players[i];
                    analysis = analysis.child(div().tabular_nums().child(format!(
                        "{} · {} {} · {} {}",
                        t(key),
                        t("checkerLoss"),
                        decimal(player.checker_equity_loss),
                        t("cubeLoss"),
                        decimal(player.cube_equity_loss)
                    )));
                }
            } else {
                analysis = analysis.child(div().text_color(p.warning_text).child(t("partial")));
            }
        }
        if !self.details.worst.is_empty() {
            analysis = analysis.child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("topLosses")),
            );
        }
        for item in &self.details.worst {
            let g = item.game_no;
            let n = item.decision.decision_no;
            let kind = t(if item.decision.kind == "checker" {
                "checkerLoss"
            } else {
                "cubeLoss"
            });
            let side = t(if item.decision.player == 0 {
                "white"
            } else {
                "black"
            });
            let label = format!(
                "{} {g} · #{n} · {side} · {kind}  {}",
                t("game"),
                decimal(item.decision.equity_loss)
            );
            analysis = analysis.child(
                gpui_kit::base::Button::new(SharedString::from(format!("library-loss-{g}-{n}")))
                    .tab_index(0)
                    .cursor_pointer()
                    .text_color(p.accent)
                    .hover(move |s| s.bg(p.selected))
                    .child(label)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                            match_id,
                            game_no: Some(g),
                            position_id: None,
                            decision_no: Some(n),
                        })
                    })),
            );
        }
        let games_section =
            if self.inspector_match_id == Some(m.id) && !self.details.games.is_empty() {
                let mut list = div()
                    .v_flex()
                    .gap(px(3.0))
                    .p(px(8.0))
                    .rounded(px(6.0))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .text_meta()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(I18n::t(locale, "library", "gameBreakdown")),
                    );
                for game in &self.details.games {
                    let gno = game.game_no;
                    let ent = entity.clone();
                    let crawford = if game.crawford { " · Cr" } else { "" };
                    let end = game
                        .result
                        .as_ref()
                        .map(|r| format!("{}–{}", r.scores_after[0], r.scores_after[1]))
                        .unwrap_or_else(|| "—".into());
                    let score = format!("{}–{} → {end}", game.white_score, game.black_score);
                    let loss = stats
                        .and_then(|s| s.games.iter().find(|g| g.game_no == gno))
                        .filter(|g| g.analyzed && !g.needs_cube_rule_reanalysis)
                        .and_then(|g| g.summary.as_ref())
                        .filter(|s| complete(s))
                        .map(|s| {
                            decimal(
                                s.players
                                    .iter()
                                    .map(|p| p.checker_equity_loss + p.cube_equity_loss)
                                    .sum(),
                            )
                        });
                    let open = super::state::row_open_event(m);
                    list =
                        list.child(
                            gpui_kit::base::Button::new(SharedString::from(format!(
                                "library-inspector-game-{gno}"
                            )))
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .px(px(6.0))
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.selected))
                            .on_click(move |_, _, cx| {
                                ent.update(cx, |_, cx| {
                                    if !matches!(open, WorkspaceEvent::OpenMatchInAnalysis { .. }) {
                                        cx.emit(open.clone());
                                        return;
                                    }
                                    cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                                        match_id,
                                        game_no: Some(gno),
                                        position_id: None,
                                        decision_no: None,
                                    });
                                });
                            })
                            .child(div().text_meta().tabular_nums().text_color(p.text).child(
                                format!("{} {gno}{crawford}", I18n::t(locale, "library", "game")),
                            ))
                            .child(
                                div()
                                    .text_meta()
                                    .tabular_nums()
                                    .text_color(p.muted)
                                    .child(score),
                            )
                            .when_some(loss, |el, value| {
                                el.child(
                                    div()
                                        .text_micro()
                                        .text_color(p.muted)
                                        .child(format!("Δ {value}")),
                                )
                            }),
                        );
                }
                Some(list)
            } else {
                None
            };

        let warnings_section =
            if self.inspector_match_id == Some(m.id) && !self.details.warnings.is_empty() {
                Some(render_import_warning_list(
                    &self.details.warnings,
                    p,
                    locale,
                ))
            } else {
                None
            };

        div()
            .id("library-inspector-scroll")
            .v_flex()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .gap(px(10.0))
            .child(
                div()
                    .v_flex()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_label()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .whitespace_normal()
                            .child(format!("#{} · {}", m.match_no, m.display_name)),
                    )
                    .when(m.display_name != m.filename, |el| {
                        el.child(
                            div()
                                .text_micro()
                                .text_color(p.muted)
                                .truncate()
                                .child(m.filename.clone()),
                        )
                    }),
            )
            .child(actions_bar)
            .child(
                div()
                    .v_flex()
                    .gap(px(6.0))
                    .child(player_row(
                        "white",
                        I18n::t(locale, "library", "white"),
                        &m.white,
                        m.white_player_id,
                        m.white_pr,
                        m.white_pr_override,
                        m.white_net_luck,
                    ))
                    .child(player_row(
                        "black",
                        I18n::t(locale, "library", "black"),
                        &m.black,
                        m.black_player_id,
                        m.black_pr,
                        m.black_pr_override,
                        m.black_net_luck,
                    )),
            )
            .when(
                m.source_available && !m.play_paused && !super::state::is_unfinished_competition(m),
                |el| {
                    el.child(self.review_buttons(
                        std::slice::from_ref(m),
                        "inspector",
                        p,
                        locale,
                        cx,
                    ))
                },
            )
            .child(analysis)
            .when_some(games_section, |el, section| el.child(section))
            .when_some(warnings_section, |el, section| el.child(section))
            .child(meta_card)
            .when(!m.tags.is_empty(), |el| {
                el.child(
                    div()
                        .v_flex()
                        .gap(px(4.0))
                        .p(px(8.0))
                        .rounded(px(6.0))
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            div()
                                .text_meta()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .child(I18n::t(locale, "library", "tags")),
                        )
                        .child(
                            div().h_flex().flex_wrap().gap(px(4.0)).children(
                                m.tags
                                    .iter()
                                    .map(|tag| tag_badge(tag, tag_color(&self.tag_styles, tag), p)),
                            ),
                        ),
                )
            })
            .when(!m.comment.trim().is_empty(), |el| {
                el.child(
                    div()
                        .v_flex()
                        .gap(px(4.0))
                        .p(px(8.0))
                        .rounded(px(6.0))
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            div()
                                .text_meta()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .child(I18n::t(locale, "library", "comment")),
                        )
                        .child(
                            div()
                                .text_body()
                                .text_color(p.text)
                                .whitespace_normal()
                                .child(m.comment.clone()),
                        ),
                )
            })
            .when(self.inspector_loading, |el| {
                el.child(
                    div()
                        .text_meta()
                        .text_color(p.muted)
                        .child(I18n::t(locale, "library", "loading")),
                )
            })
    }
}
