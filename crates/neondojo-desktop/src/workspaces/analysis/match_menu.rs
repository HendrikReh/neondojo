//! **Match**: everything for the whole match and the tools for the position on the board,
//! with the windows for its details, its displayed analysis and a new analysis.
use super::{
    header::{match_result, match_title},
    jobs::AnalysisLaunchOptions,
    *,
};
use crate::{
    keybindings::{ExportCurrentMatch, ImportMatchFiles},
    theme::{CONTROL_HEIGHT, NeonPalette, NeonTypographyExt},
    ui::{
        action_button::ActionButton,
        choice::{Choice, ChoiceGroup},
        engine_choices::{EnginePurpose, depth_radios, engine_radios},
        icons::ActionIconName,
        modal::{ModalConfig, ModalSize, open_modal_dialog},
    },
};
use gpui_kit::{
    Anchor, AnyElement, ClickEvent, FontWeight, Pixels,
    component::{
        WindowExt,
        button::Button,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
};
use neondojo::benchmarks::estimate::EstimateUnavailableReason;
use neondojo_i18n::{I18n, Locale, Param, format_eta, format_pr};

/// What every window opened from the menu has below its content.
type Footer = fn(&mut Window, &mut App) -> AnyElement;

fn catalog(locale: Locale, key: &'static str) -> &'static str {
    I18n::t(locale, "analysis-catalog", key)
}

/// The engine of a stored analysis with its depth.
fn analysis_name(entry: &AnalysisCatalogEntry) -> String {
    let engine = crate::review::clean_engine_label(&entry.engine);
    match &entry.depth {
        Some(depth) => format!("{engine} · {depth}"),
        None => engine,
    }
}

/// A stored analysis with everything that tells it from the others of the match.
fn analysis_caption(entry: &AnalysisCatalogEntry, locale: Locale) -> String {
    let scope = if entry.scope == "game" {
        let number = entry
            .game_no
            .map_or_else(|| "—".into(), |number| number.to_string());
        I18n::format(
            locale,
            "analysis-catalog",
            "game",
            &[("number", number.into())],
        )
    } else {
        I18n::t(locale, "analysis-catalog", &entry.scope).to_owned()
    };
    let coverage = I18n::format(
        locale,
        "analysis-catalog",
        "coverage",
        &[
            ("checker", entry.checker_count.into()),
            ("cube", entry.cube_count.into()),
        ],
    );
    format!("{} · {scope} ({coverage})", analysis_name(entry))
}

/// What the library knows about the match, as label and value. Unknown facts are left out.
fn match_details(meta: &DatabaseMatch, locale: Locale) -> Vec<(&'static str, String)> {
    let library = |key| I18n::t(locale, "library", key);
    let text = |text: &Option<String>| text.clone().filter(|text| !text.trim().is_empty());
    let pr = |key, pr: Option<f64>| {
        let label = I18n::t(locale, "analysis-match-header", key);
        (label, pr.map(|pr| format_pr(locale, pr)))
    };
    let played = meta.played_on;
    [
        (library("result"), match_result(meta)),
        (
            library("played"),
            played.map(|date| crate::i18n::format_match_date_medium(locale, date)),
        ),
        (library("tournament"), text(&meta.tournament)),
        (library("round"), text(&meta.round)),
        (library("place"), text(&meta.place)),
        pr("whitePr", meta.white_pr),
        pr("blackPr", meta.black_pr),
    ]
    .into_iter()
    .filter_map(|(label, value)| Some((label, value?)))
    .collect()
}

/// Changes the next analysis and estimates its duration again.
fn change_options(
    controller: &Entity<MatchAnalysisJobEntity>,
    match_id: Option<Uuid>,
    game_no: Option<i32>,
    cx: &mut App,
    change: impl FnOnce(&mut AnalysisLaunchOptions),
) {
    controller.update(cx, |jobs, cx| {
        let mut options = jobs.options.clone();
        change(&mut options);
        let one_game = options.scope_current_game;
        jobs.set_options(
            options.engine,
            options.plies,
            one_game,
            match_id,
            game_no,
            cx,
        );
    });
}

/// A name that closes the window and opens the player.
fn player_link(
    id: &'static str,
    name: &str,
    p: NeonPalette,
    cx: &Context<AnalysisWorkspace>,
) -> impl IntoElement + use<> {
    let workspace = cx.weak_entity();
    let player = name.to_owned();
    super::answer::link(id, name.to_owned(), p, move |_, window, cx| {
        window.close_dialog(cx);
        let player = player.clone();
        let _ = workspace.update(cx, |_, cx| {
            crate::events::open_player_by_name(player, None, false, cx);
        });
    })
}

/// Everything the window leaves after a dialog's title, padding and margins.
pub(super) fn dialog_height(window: &Window) -> Pixels {
    (window.viewport_size().height - px(180.)).max(px(320.))
}

impl AnalysisWorkspace {
    pub(super) fn match_menu(
        &self,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        self.match_id?;
        let shown = self.shown_position().is_some();
        let bookmarks = shown && !self.bookmark_busy && !self.opening_book_loading;
        let bookmarked = self.bookmarked && shown;
        let edits = shown && self.active_cube_decision().is_none();
        let has_id = self.board_ids().is_some();
        // A saved position without its match has nothing to analyze, collect or export.
        let whole = self.source_available();
        let tests = self.can_test() && !self.session.testing;
        let analyze = self.analyze_label();
        let focus = self.focus_handle.clone();
        let workspace = cx.weak_entity();
        let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
            type Tool = fn(&mut AnalysisWorkspace, &mut Window, &mut Context<AnalysisWorkspace>);
            let item = |label: String, run: Tool| {
                let workspace = workspace.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = workspace.update(cx, |ws, cx| run(ws, window, cx));
                })
            };
            let dialog = |group, key| format!("{}…", I18n::t(locale, group, key));
            let bookmark = if bookmarked { "remove" } else { "save" };
            menu.action_context(focus.clone())
                .item(item(
                    dialog("analysis-match-header", "details"),
                    Self::open_match_details,
                ))
                .item(item(
                    dialog("analysis-catalog", "analysis"),
                    Self::open_analysis_choice,
                ))
                .when(whole, |menu| {
                    menu.item(item(
                        dialog("analysis-catalog", analyze),
                        Self::open_analysis_options,
                    ))
                })
                .separator()
                .item(
                    item(
                        I18n::t(locale, "candidate", "test").into(),
                        Self::test_yourself,
                    )
                    .disabled(!tests),
                )
                .when(whole, |menu| {
                    menu.item(item(
                        dialog("workspace", "collectCards"),
                        Self::collect_cards,
                    ))
                    .item(item(
                        I18n::t(locale, "analysis-catalog", "studyReport").into(),
                        Self::open_study_report,
                    ))
                })
                .separator()
                .item(
                    PopupMenuItem::new(I18n::t(locale, "position-bookmark", bookmark))
                        .action(Box::new(ToggleBookmark))
                        .disabled(!bookmarks),
                )
                .item(item(dialog("position-editor", "edit"), Self::edit_position).disabled(!edits))
                .item(
                    item(
                        I18n::t(locale, "workspace", "findPosition").into(),
                        Self::find_position,
                    )
                    .disabled(!has_id),
                )
                .item(
                    PopupMenuItem::new(I18n::t(locale, "position-editor", "copyPositionId"))
                        .action(Box::new(CopyPositionId))
                        .disabled(!has_id),
                )
                .separator()
                .item(
                    PopupMenuItem::new(dialog("app", "app.importPlain"))
                        .action(Box::new(ImportMatchFiles)),
                )
                .when(whole, |menu| {
                    menu.item(
                        PopupMenuItem::new(dialog("analysis-match-header", "export"))
                            .action(Box::new(ExportCurrentMatch)),
                    )
                })
        };
        Some(
            Button::new("analysis-match-menu")
                .h(px(CONTROL_HEIGHT))
                .text_control()
                .label(I18n::t(locale, "library", "match"))
                .dropdown_caret(true)
                .dropdown_menu_with_anchor(Anchor::TopRight, menu),
        )
    }

    fn edit_position(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.shown_position().map(|pos| pos.id) else {
            return;
        };
        // The window gives the focus back to whatever has it now. A menu would be gone by then.
        self.focus_handle.focus(window, cx);
        let workspace = cx.entity();
        crate::workspaces::position_editor::open(
            Some(id),
            move |position, cx| {
                workspace.update(cx, |_, cx| {
                    cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                        match_id: position.match_uuid,
                        game_no: Some(position.game_no),
                        position_id: Some(position.id),
                        decision_no: None,
                    });
                });
            },
            window,
            cx,
        );
    }

    fn find_position(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((position_id, _)) = self.board_ids() {
            let position_id = position_id.to_owned();
            cx.emit(WorkspaceEvent::SearchPositionInLibrary { position_id });
        }
    }

    fn open_study_report(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(match_id) = self.match_id {
            cx.emit(WorkspaceEvent::OpenStudyReport { match_id });
        }
    }

    // ── Match details ────────────────────────────────────────────────────────

    fn open_match_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        let config = ModalConfig::new(UiText::localized("analysis-match-header", "details"))
            .size(ModalSize::Compact);
        let body = cx.weak_entity();
        open_modal_dialog(
            window,
            cx,
            config,
            move |_, cx| {
                body.update(cx, |ws, cx| ws.match_details_body(cx))
                    .unwrap_or_else(|_| div().into_any_element())
            },
            None::<Footer>,
            None,
        );
    }

    fn match_details_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let summary = self.match_summary.as_ref();
        let meta = self.match_meta.as_ref();
        let title = summary.map(|summary| {
            let title = div()
                .h_flex()
                .flex_wrap()
                .gap_x(px(4.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text);
            let title = if summary.manual_position {
                title.child(match_title(summary))
            } else {
                title
                    .child(player_link(
                        "match-details-white-player",
                        &summary.white,
                        p,
                        cx,
                    ))
                    .child("–")
                    .child(player_link(
                        "match-details-black-player",
                        &summary.black,
                        p,
                        cx,
                    ))
            };
            title.children(meta.map(|meta| format!("· #{}", meta.match_no)))
        });
        let length = summary.map(|summary| {
            let label = I18n::t(locale, "profile", "match_length");
            (label, I18n::match_length(locale, summary.match_length))
        });
        let known = meta.map(|meta| match_details(meta, locale));
        div()
            .id("match-details")
            .test_support()
            .v_flex()
            .gap(px(6.))
            .text_body()
            .children(title)
            .children(length.into_iter().chain(known.into_iter().flatten()).map(
                |(label, value)| {
                    div()
                        .id(SharedString::from(format!("match-detail-{label}")))
                        .test_support()
                        .aria_label(format!("{label}: {value}"))
                        .h_flex()
                        .items_start()
                        .gap(px(12.))
                        .child(
                            div()
                                .w(px(130.))
                                .flex_shrink_0()
                                .text_color(p.muted)
                                .child(label),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .tabular_nums()
                                .text_color(p.text)
                                .child(value),
                        )
                },
            ))
            .into_any_element()
    }

    // ── Displayed analysis ───────────────────────────────────────────────────

    fn open_analysis_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        let config = ModalConfig::new(UiText::localized("analysis-catalog", "analysis"));
        let body = cx.weak_entity();
        open_modal_dialog(
            window,
            cx,
            config,
            move |window, cx| {
                body.update(cx, |ws, cx| ws.analysis_choice_body(window, cx))
                    .unwrap_or_else(|_| div().into_any_element())
            },
            None::<Footer>,
            None,
        );
    }

    /// The stored analyses of the match. A click shows one of them everywhere.
    fn analysis_choice_body(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let chosen = self.catalog_selected_id.as_deref();
        let automatic = catalog(locale, "automatic");
        // Automatic says what it stands for, but only while it is the choice.
        let automatic = match &self.catalog_selected {
            Some(entry) if chosen.is_none() => format!("{automatic} ({})", analysis_name(entry)),
            _ => automatic.to_owned(),
        };
        let workspace = cx.weak_entity();
        let pick = |id: Option<String>| {
            let workspace = workspace.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                window.close_dialog(cx);
                let _ = workspace.update(cx, |ws, cx| {
                    ws.select_displayed_analysis(id.clone(), window, cx);
                });
            }
        };
        let missing = if self.catalog_loading {
            None
        } else if self.catalog_items.is_empty() {
            Some("none")
        } else {
            (chosen.is_some() && self.catalog_selected.is_none()).then_some("unavailable")
        };
        // A wrapping button fills its row, so all choices have the same width.
        let row = || div().w_full().h_flex();
        let rows: Vec<_> = self
            .catalog_items
            .iter()
            .map(|entry| {
                let full_name = entry.engine.trim();
                let shortened = full_name != crate::review::clean_engine_label(full_name);
                let button =
                    ActionButton::new(SharedString::from(format!("catalog-pick-{}", entry.id)))
                        .label(analysis_caption(entry, locale))
                        .wrap_label()
                        .active(chosen == Some(entry.id.as_str()))
                        .when(shortened, |button| button.tooltip(full_name.to_owned()))
                        .palette(p)
                        .on_click(pick(Some(entry.id.clone())));
                row().items_center().gap(px(6.)).child(button).children(
                    (entry.source == "native").then(|| {
                        let id = entry.id.clone();
                        ActionButton::new(SharedString::from(format!("catalog-del-{id}")))
                            .icon(ActionIconName::Delete)
                            .dense_nav()
                            .danger()
                            .tooltip(catalog(locale, "deleteAnalysis"))
                            .palette(p)
                            .on_click(cx.listener(move |ws, _, window, cx| {
                                ws.confirm_delete_analysis(id.clone(), window, cx);
                            }))
                    }),
                )
            })
            .collect();
        div()
            .id("analysis-catalog-menu")
            .test_support()
            .max_h(dialog_height(window))
            .overflow_y_scroll()
            .v_flex()
            .items_start()
            .gap(px(6.))
            .child(
                row().child(
                    ActionButton::new("catalog-opt-auto")
                        .label(automatic)
                        .wrap_label()
                        .active(chosen.is_none())
                        .palette(p)
                        .on_click(pick(None)),
                ),
            )
            .children(rows)
            .children(missing.map(|key| {
                div()
                    .id("analysis-catalog-missing")
                    .test_support()
                    .aria_label(catalog(locale, key))
                    .text_meta()
                    .text_color(p.muted)
                    .child(catalog(locale, key))
            }))
            .children(self.catalog_next_cursor.is_some().then(|| {
                let key = if self.catalog_loading {
                    "loading"
                } else {
                    "more"
                };
                ActionButton::new("catalog-load-more")
                    .label(catalog(locale, key))
                    .disabled(self.catalog_loading)
                    .palette(p)
                    .on_click(cx.listener(|ws, _, window, cx| {
                        if let Some((id, cursor)) = ws.match_id.zip(ws.catalog_next_cursor.clone())
                        {
                            ws.refresh_catalog(id, Some(cursor), window, cx);
                        }
                    }))
            }))
            .into_any_element()
    }

    fn confirm_delete_analysis(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let revision = self.catalog_source_revision;
        let workspace = cx.weak_entity();
        let (named, shown) = (workspace.clone(), id.clone());
        let config = ModalConfig::new(UiText::localized("analysis-catalog", "deleteAnalysis"))
            .size(ModalSize::Compact);
        open_modal_dialog(
            window,
            cx,
            config,
            move |_, cx| {
                let locale = current_locale(cx);
                let p = NeonTheme::current_palette(cx);
                let caption = named.read_with(cx, |ws, _| {
                    let entry = ws.catalog_items.iter().find(|entry| entry.id == shown);
                    entry.map(|entry| analysis_caption(entry, locale))
                });
                let line = |key, name, value: String| {
                    I18n::format(
                        locale,
                        "analysis-catalog",
                        key,
                        &[(name, Param::from(value))],
                    )
                };
                div()
                    .v_flex()
                    .gap(px(8.))
                    .child(div().text_body().text_color(p.text).child(line(
                        "deleteNamed",
                        "name",
                        caption.ok().flatten().unwrap_or_default(),
                    )))
                    .child(div().text_meta().text_color(p.muted).child(line(
                        "matchRevision",
                        "revision",
                        revision.to_string(),
                    )))
                    .into_any_element()
            },
            Some(move |_: &mut Window, cx: &mut App| {
                let locale = current_locale(cx);
                let p = NeonTheme::current_palette(cx);
                let workspace = workspace.clone();
                let id = id.clone();
                div()
                    .h_flex()
                    .gap(px(8.))
                    .justify_end()
                    .child(
                        ActionButton::new("confirm-del-analysis-cancel")
                            .label(I18n::t(locale, "profile", "cancel"))
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("confirm-del-analysis-ok")
                            .label(I18n::t(locale, "library", "delete"))
                            .danger_solid()
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                let _ = workspace.update(cx, |ws, cx| {
                                    ws.delete_catalog_entry(id.clone(), revision, window, cx);
                                });
                                window.close_dialog(cx);
                            }),
                    )
                    .into_any_element()
            }),
            None,
        );
    }

    // ── A new analysis ───────────────────────────────────────────────────────

    /// The key of the text that names a new analysis.
    fn analyze_label(&self) -> &'static str {
        if self.catalog_items.is_empty() && self.catalog_selected.is_none() {
            "analyze"
        } else {
            "analyzeAgain"
        }
    }

    fn open_analysis_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(match_id) = self.match_id else {
            return;
        };
        self.focus_handle.focus(window, cx);
        let game_no = self.current_game_no;
        self.job_controller.update(cx, |jobs, cx| {
            let game_no = game_no.filter(|_| jobs.options.scope_current_game);
            jobs.refresh_estimate(match_id, game_no, cx);
        });
        let start = {
            let workspace = cx.weak_entity();
            move |cx: &mut App| {
                workspace
                    .update(cx, |ws, cx| ws.start_chosen_analysis(match_id, cx))
                    .unwrap_or(false)
            }
        };
        let confirm = start.clone();
        let config = ModalConfig::new(UiText::localized("analysis-catalog", self.analyze_label()))
            .on_confirm(Rc::new(move |_, _, cx| confirm(cx)));
        let body = cx.weak_entity();
        let jobs = self.job_controller.clone();
        open_modal_dialog(
            window,
            cx,
            config,
            move |_, cx| {
                body.update(cx, |ws, cx| ws.analysis_options_body(cx))
                    .unwrap_or_else(|_| div().into_any_element())
            },
            Some(move |_: &mut Window, cx: &mut App| {
                let locale = current_locale(cx);
                let p = NeonTheme::current_palette(cx);
                let start = start.clone();
                div()
                    .h_flex()
                    .gap(px(8.))
                    .justify_end()
                    .child(
                        ActionButton::new("opt-cancel")
                            .label(I18n::t(locale, "profile", "cancel"))
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("opt-start-now")
                            .label(catalog(locale, "start"))
                            .primary()
                            .disabled(!jobs.read(cx).can_start())
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                if start(cx) {
                                    window.close_dialog(cx);
                                }
                            }),
                    )
                    .into_any_element()
            }),
            None,
        );
    }

    /// Starts what the window shows. Says whether it could.
    fn start_chosen_analysis(&mut self, match_id: Uuid, cx: &mut Context<Self>) -> bool {
        let game_no = self.current_game_no;
        let shown = self.match_id == Some(match_id);
        self.job_controller.update(cx, |jobs, cx| {
            let starts = shown && jobs.can_start();
            if starts {
                let game_no = game_no.filter(|_| jobs.options.scope_current_game);
                jobs.start_match_analysis(match_id, game_no, None, None, cx);
            }
            starts
        })
    }

    fn analysis_options_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let match_id = self.match_id;
        let game_no = self.current_game_no;
        let controller = &self.job_controller;
        let jobs = controller.read(cx);
        let options = jobs.options.clone();
        let busy = jobs.busy_submitting;
        let row = |label: &'static str, choices: AnyElement| {
            div()
                .v_flex()
                .items_start()
                .gap(px(4.))
                .child(div().text_meta().text_color(p.muted).child(label))
                .child(choices)
        };
        let profile = |key| I18n::t(locale, "profile", key);
        let target = controller.clone();
        let engine = engine_radios(
            "analysis-match-engine-group",
            EnginePurpose::Analysis,
            &jobs.engines,
            options.engine,
            locale,
            move |&engine, _, cx| {
                change_options(&target, match_id, game_no, cx, |next| next.engine = engine);
            },
        )
        .disabled(busy);
        let target = controller.clone();
        let depth = depth_radios(
            "analysis-match-depth-group",
            locale,
            jobs.allowed_plies(options.engine),
            options.plies,
            move |&plies, _, cx| {
                change_options(&target, match_id, game_no, cx, |next| next.plies = plies);
            },
        )
        .disabled(busy);
        let target = controller.clone();
        let game = game_no.map_or_else(
            || catalog(locale, "currentGame").to_owned(),
            |game| {
                I18n::format(
                    locale,
                    "analysis-catalog",
                    "game",
                    &[("number", game.into())],
                )
            },
        );
        let scope = ChoiceGroup::new("analysis-match-scope-group")
            .flex_none()
            .selected_index(Some(usize::from(options.scope_current_game)))
            .child(catalog(locale, "match"))
            .child(Choice::new(game).disabled(game_no.is_none()))
            .on_change(move |&index, _, cx| {
                change_options(&target, match_id, game_no, cx, |next| {
                    next.scope_current_game = index == 1;
                });
            });
        div()
            .id("analysis-options")
            .test_support()
            .v_flex()
            .gap(px(12.))
            .child(row(profile("engine"), engine.into_any_element()))
            .child(row(profile("plies"), depth.into_any_element()))
            .child(row(profile("scope"), scope.into_any_element()))
            .child(
                div()
                    .id("analysis-time-estimate")
                    .test_support()
                    .text_meta()
                    .tabular_nums()
                    .text_color(p.muted)
                    .child(estimate_text(jobs, locale)),
            )
            .into_any_element()
    }
}

/// How long the chosen analysis takes, or why nobody knows.
fn estimate_text(jobs: &MatchAnalysisJobEntity, locale: Locale) -> String {
    let text = |key| I18n::t(locale, "analysis-time-estimate", key).to_owned();
    if jobs.estimate_loading {
        return text("loading");
    }
    let Some(estimate) = &jobs.estimate else {
        return catalog(locale, "chooseDepth").to_owned();
    };
    let Some(duration) = estimate.estimated_ms else {
        return text(match estimate.unavailable_reason {
            Some(EstimateUnavailableReason::NoMatchingBenchmark) => "no_matching_benchmark",
            Some(EstimateUnavailableReason::EngineUnavailable) => "engine_unavailable",
            Some(EstimateUnavailableReason::NoCheckerMoves) => "no_checker_moves",
            None => "unavailable",
        });
    };
    let duration = I18n::format(
        locale,
        "analysis-time-estimate",
        "estimate",
        &[("duration", format_eta(locale, duration).into())],
    );
    let moves = I18n::format(
        locale,
        "analysis-time-estimate",
        "moves",
        &[
            ("moves", estimate.position_count.into()),
            ("plies", jobs.options.plies.into()),
        ],
    );
    format!("{duration} · {moves}")
}
