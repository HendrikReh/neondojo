//! Native macOS match & recursive folder import bar, collapsible Finder
//! [`MatchDropZone`], cooperative-cancel progress panel, and [`ImportWarning`] list.

use crate::events::WorkspaceEvent;
use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::destination_picker::{
    Destination, MAX_ONE_CLICK_DESTINATIONS, destination_radios, destination_select,
};
use crate::ui::drop_zone::MatchDropZone;
use crate::ui::icons::{ActionIconName, action_icon};
use crate::workspaces::library::LibraryWorkspace;
use crate::workspaces::library::state::{
    ImportFileStatus, ImportRowFilter, ImportRunState, accepts_library_matches, can_empty_database,
    database_description, database_display_name, format_import_warning,
};
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ListSizingBehavior, ParentElement,
    SharedString, Styled, TestSupportExt, Window, base::StyledExt, component::radio::Radio, div,
    list, prelude::FluentBuilder, px,
};
use neondojo::model::ImportWarning;
use neondojo::play::PAUSED_MATCHES_DATABASE_ID;
use neondojo_i18n::{I18n, Locale, Param};
use std::rc::Rc;

pub(super) const RESULTS_MAX_HEIGHT: f32 = 220.0;

impl LibraryWorkspace {
    pub(super) fn render_import_header(
        &self,
        p: NeonPalette,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity();
        let running = self.import_run.as_ref().is_some_and(|r| r.running);
        let destinations: Vec<_> = self
            .databases
            .iter()
            .filter(|db| accepts_library_matches(db.id))
            .collect();
        let active_target_id = self.effective_import_database_id();

        let mut dest_strip = div()
            .h_flex()
            .items_center()
            .gap(px(4.0))
            .flex_wrap()
            .child(div().text_meta().text_color(p.muted).child(I18n::t(
                locale,
                "library",
                "importInto",
            )));

        if destinations.len() <= MAX_ONE_CLICK_DESTINATIONS {
            let label = I18n::t(locale, "library", "importIntoName");
            dest_strip = dest_strip.child(
                destination_radios(
                    "library-import-destination-radios",
                    destinations.into_iter().map(|db| {
                        let name = database_display_name(db, locale);
                        (
                            db.id,
                            Radio::from(name.clone())
                                .accessibility_label(format!("{label}: {name}")),
                        )
                    }),
                    active_target_id,
                    |ws, id, _, _| ws.import_database_id = Some(id),
                    cx,
                )
                .disabled(running),
            );
        } else {
            let select = destination_select(
                "library-import-destination-select",
                destinations
                    .into_iter()
                    .map(|db| Destination {
                        id: db.id,
                        name: database_display_name(db, locale).into(),
                    })
                    .collect(),
                active_target_id,
                |ws, id, _, _| ws.import_database_id = Some(id),
                window,
                cx,
            );
            dest_strip = dest_strip.child(
                div().w(px(220.)).max_w_full().h_8().child(
                    select
                        .search_placeholder(I18n::t(
                            locale,
                            "recurring-mistakes",
                            "searchDatabases",
                        ))
                        .accessibility_label(I18n::t(locale, "library", "importIntoName"))
                        .disabled(running),
                ),
            );
        }

        let active_db = self
            .selected_database_id
            .and_then(|id| self.databases.iter().find(|d| d.id == id))
            .cloned();
        let active_db_label = active_db
            .as_ref()
            .map(|db| database_display_name(db, locale))
            .unwrap_or_else(|| I18n::t(locale, "library", "allDatabases").to_string());
        let active_db_desc = active_db
            .as_ref()
            .map(|db| database_description(db, locale).to_string())
            .filter(|s| !s.is_empty());
        let (scope_total, scope_analyzed) = match &active_db {
            Some(db) => (db.match_count, db.analyzed_count),
            None => (
                self.databases.iter().map(|d| d.match_count).sum(),
                self.databases.iter().map(|d| d.analyzed_count).sum(),
            ),
        };
        let unanalyzed_count = active_db.as_ref().map_or_else(
            || self.databases.iter().map(|d| d.eligible_count).sum::<i64>(),
            |d| d.eligible_count,
        );
        let can_analyze_unanalyzed = self.facade.is_some()
            && unanalyzed_count > 0
            && self.selected_database_id != Some(PAUSED_MATCHES_DATABASE_ID);

        let title_bar = div()
            .h_flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(8.0))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(
                        ActionButton::new("library-sidebar-toggle")
                            .icon(if self.sidebar_collapsed {
                                ActionIconName::Expand
                            } else {
                                ActionIconName::Collapse
                            })
                            .tooltip(I18n::t(locale, "library", "toggleSidebar"))
                            .dense_nav()
                            .palette(p)
                            .on_click(cx.listener(|ws, _, _, cx| {
                                ws.sidebar_collapsed = !ws.sidebar_collapsed;
                                ws.persist_library_prefs(cx);
                                cx.notify();
                            })),
                    )
                    .child(div().text_panel().text_color(p.text).child(active_db_label))
                    .when(scope_total > 0, |el| {
                        el.child(
                            div()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(p.surface_alt)
                                .border_1()
                                .border_color(p.border)
                                .text_micro()
                                .tabular_nums()
                                .text_color(p.muted)
                                .child(I18n::format(
                                    locale,
                                    "library",
                                    "analyzedCoverageTooltip",
                                    &[
                                        ("analyzed", Param::from(scope_analyzed)),
                                        ("total", Param::from(scope_total)),
                                    ],
                                )),
                        )
                    })
                    .when_some(active_db_desc, |el, desc| {
                        el.child(div().text_meta().text_color(p.muted).truncate().child(desc))
                    })
                    .when_some(active_db, |el, db| {
                        let edit_db = db.clone();
                        let remove_db = db.clone();
                        let ent_edit = entity.clone();
                        let ent_remove = entity.clone();
                        let show_remove = db.id != PAUSED_MATCHES_DATABASE_ID;
                        let remove_disabled =
                            self.facade.is_none() || (db.is_system && !can_empty_database(&db));
                        let remove_label = if db.is_system {
                            I18n::t(locale, "library", "clearDatabase")
                        } else {
                            I18n::t(locale, "library", "deleteDatabase")
                        };
                        el.child(
                            div()
                                .id("library-active-db-actions")
                                .test_support()
                                .h_flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    ActionButton::new("library-edit-db-btn")
                                        .icon(ActionIconName::Edit)
                                        .tooltip(I18n::t(locale, "library", "editDatabase"))
                                        .dense_nav()
                                        .palette(p)
                                        .disabled(self.facade.is_none())
                                        .on_click(move |_, window, cx| {
                                            let db_clone = edit_db.clone();
                                            ent_edit.update(cx, |this, cx| {
                                                this.open_database_form_modal(
                                                    Some(db_clone),
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }),
                                )
                                .when(show_remove, |inner| {
                                    inner.child(
                                        ActionButton::new("library-remove-db-btn")
                                            .icon(ActionIconName::Delete)
                                            .tooltip(remove_label)
                                            .variant(ActionButtonVariant::Danger)
                                            .dense_nav()
                                            .palette(p)
                                            .disabled(remove_disabled)
                                            .on_click(move |_, window, cx| {
                                                let db_clone = remove_db.clone();
                                                ent_remove.update(cx, |this, cx| {
                                                    this.open_confirm_database_modal(
                                                        db_clone, window, cx,
                                                    );
                                                });
                                            }),
                                    )
                                }),
                        )
                    })
                    .when(can_analyze_unanalyzed, |el| {
                        let ent = entity.clone();
                        let db_id = self.selected_database_id;
                        el.child(
                            ActionButton::new("library-analyze-unanalyzed-btn")
                                .icon(ActionIconName::Analysis)
                                .label(if self.applied_filters.has_active_filters() {
                                    I18n::t(locale, "library", "analyzeFiltered").to_string()
                                } else {
                                    I18n::format(
                                        locale,
                                        "library",
                                        "analyzeUnanalyzed",
                                        &[("count", Param::from(unanalyzed_count))],
                                    )
                                })
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    ent.update(cx, |this, cx| {
                                        this.analyze_unanalyzed_in_database(db_id, cx);
                                    });
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_wrap()
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(2.))
                            .rounded(px(7.))
                            .bg(p.surface_alt)
                            .p(px(2.))
                            .child({
                                let ent = entity.clone();
                                ActionButton::new("library-import-files-btn")
                                    .icon(ActionIconName::Import)
                                    .label(I18n::t(locale, "app", "app.importPlain"))
                                    .primary()
                                    .palette(p)
                                    .disabled(running || self.facade.is_none())
                                    .on_click(move |_, _, cx| {
                                        ent.update(cx, |this, cx| {
                                            this.prompt_import_files(cx);
                                        });
                                    })
                            })
                            .child({
                                let ent = entity.clone();
                                ActionButton::new("library-import-folder-btn")
                                    .icon(ActionIconName::ImportFolder)
                                    .dense_nav()
                                    .tooltip(I18n::t(locale, "library", "importFolderHelp"))
                                    .palette(p)
                                    .disabled(running || self.facade.is_none())
                                    .on_click(move |_, _, cx| {
                                        ent.update(cx, |this, cx| {
                                            this.prompt_import_folder(cx);
                                        });
                                    })
                            }),
                    )
                    .child({
                        let ent = entity.clone();
                        crate::ui::panel_toggle(
                            "library-toggle-dropzone-btn",
                            I18n::t(locale, "app", "app.dropZoneTitle"),
                            Some(if self.show_drop_zone {
                                ActionIconName::Collapse
                            } else {
                                ActionIconName::Expand
                            }),
                            self.show_drop_zone,
                        )
                        .on_click(move |_, _, cx| {
                            ent.update(cx, |this, cx| {
                                this.show_drop_zone = !this.show_drop_zone;
                                cx.notify();
                            });
                        })
                    })
                    .child(dest_strip),
            );

        div()
            .id("library-import-header")
            .test_support()
            .v_flex()
            .gap(px(6.0))
            .child(title_bar)
            .when(self.show_drop_zone, |this| {
                let ent_drop = entity.clone();
                let ent_browse = entity.clone();
                this.child(
                    MatchDropZone::new("library-match-dropzone")
                        .busy(running)
                        .palette(p)
                        .on_drop_batch(move |batch, _, cx| {
                            ent_drop.update(cx, |this, cx| {
                                this.start_import_batch(batch, cx);
                            });
                        })
                        .on_browse(move |_, _, cx| {
                            ent_browse.update(cx, |this, cx| {
                                this.prompt_import_files(cx);
                            });
                        }),
                )
            })
            .when_some(self.import_run.as_ref(), |this, run| {
                this.child(self.render_import_run_panel(run, p, locale, cx))
            })
    }

    fn render_import_run_panel(
        &self,
        run: &ImportRunState,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity();
        let heading = if run.running {
            I18n::format(
                locale,
                "library",
                "importProgress",
                &[
                    ("done", Param::from(run.done as i64)),
                    ("total", Param::from(run.total as i64)),
                ],
            )
        } else if run.stopped {
            I18n::format(
                locale,
                "library",
                "importStopped",
                &[
                    ("done", Param::from(run.done as i64)),
                    ("total", Param::from(run.total as i64)),
                ],
            )
        } else {
            I18n::format(
                locale,
                "library",
                "importFinished",
                &[("total", Param::from(run.total as i64))],
            )
        };

        let counts = I18n::format(
            locale,
            "library",
            "importCounts",
            &[
                ("imported", Param::from(run.imported as i64)),
                ("duplicates", Param::from(run.duplicates as i64)),
                ("failed", Param::from(run.failed as i64)),
            ],
        );

        let skipped_total = run.skipped_unsupported + run.ignored_hidden;
        let pct = if run.total > 0 {
            ((run.done as f32 / run.total as f32) * 100.0).clamp(0.0, 100.0)
        } else {
            100.0
        };

        struct PreparedImportRow {
            row_id: SharedString,
            open_btn_id: SharedString,
            display_name: String,
            badge_text: String,
            badge_fg: gpui_kit::Hsla,
            badge_bg: gpui_kit::Hsla,
            open_match_id: Option<uuid::Uuid>,
            warnings: Vec<ImportWarning>,
        }

        let filtered_indices = run.filtered_row_indices();
        let prepared_rows: Rc<Vec<PreparedImportRow>> = Rc::new(
            filtered_indices
                .into_iter()
                .filter_map(|idx| run.rows.get(idx).map(|row| (idx, row)))
                .map(|(idx, row)| {
                    let (badge_text, badge_fg, badge_bg, open_match_id, warnings): (
                        String,
                        gpui_kit::Hsla,
                        gpui_kit::Hsla,
                        Option<uuid::Uuid>,
                        Vec<ImportWarning>,
                    ) = match &row.status {
                        ImportFileStatus::Imported {
                            match_id,
                            position_count,
                            warnings,
                        } => (
                            format!(
                                "{} · {}",
                                I18n::t(locale, "library", "importedFile"),
                                I18n::format(
                                    locale,
                                    "app",
                                    "app.importCount",
                                    &[("count", Param::from(*position_count as i64))],
                                )
                            ),
                            p.success_text,
                            p.success_bg,
                            Some(*match_id),
                            warnings.clone(),
                        ),
                        ImportFileStatus::Duplicate { match_id, warnings } => (
                            I18n::t(locale, "library", "duplicate").to_string(),
                            p.warning_text,
                            p.warning_bg,
                            Some(*match_id),
                            warnings.clone(),
                        ),
                        ImportFileStatus::Failed(err) => {
                            (err.clone(), p.danger_text, p.danger_bg, None, Vec::new())
                        }
                    };
                    let domain_key = open_match_id
                        .map(|mid| format!("{mid}-{idx}"))
                        .unwrap_or_else(|| format!("{}-{idx}", row.display_name));
                    PreparedImportRow {
                        row_id: SharedString::from(format!("library-import-row-{domain_key}")),
                        open_btn_id: SharedString::from(format!(
                            "library-import-open-{domain_key}"
                        )),
                        display_name: row.display_name.clone(),
                        badge_text,
                        badge_fg,
                        badge_bg,
                        open_match_id,
                        warnings,
                    }
                })
                .collect(),
        );

        let has_filtered_rows = !prepared_rows.is_empty();
        let listed = self.import_result_list.item_count();
        if listed != prepared_rows.len() {
            self.import_result_list.reset(prepared_rows.len());
        }
        let list_entity = entity.clone();
        let rows_list = list(self.import_result_list.clone(), move |idx, _, _| {
            let Some(row) = prepared_rows.get(idx) else {
                return div().into_any_element();
            };
            let status = div()
                .id("library-import-status")
                .test_support()
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .bg(row.badge_bg)
                .text_meta()
                .text_color(row.badge_fg)
                .whitespace_normal()
                .child(row.badge_text.clone());
            let heading = div().h_flex().items_center().gap(px(8.0)).child(
                div()
                    .text_label()
                    .text_color(p.text)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(row.display_name.clone()),
            );
            let item = div()
                .id(row.row_id.clone())
                .test_support()
                .w_full()
                .v_flex()
                .gap(px(4.0))
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface);
            let item = if let Some(mid) = row.open_match_id {
                let ent = list_entity.clone();
                item.child(
                    heading.child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .flex_shrink_0()
                            .child(status)
                            .child(
                                ActionButton::new(row.open_btn_id.clone())
                                    .icon(ActionIconName::Open)
                                    .label(I18n::t(locale, "workspace", "openMatch"))
                                    .palette(p)
                                    .on_click(move |_, _, cx| {
                                        ent.update(cx, |_, cx| {
                                            cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                                                match_id: mid,
                                                game_no: None,
                                                position_id: None,
                                                decision_no: None,
                                            });
                                        });
                                    }),
                            ),
                    ),
                )
            } else {
                item.child(heading).child(status)
            };
            div()
                .w_full()
                .pb(px(4.0))
                .child(item.when(!row.warnings.is_empty(), |item| {
                    item.child(render_import_warning_list(&row.warnings, p, locale))
                }))
                .into_any_element()
        })
        .with_sizing_behavior(ListSizingBehavior::Infer)
        .max_h(px(RESULTS_MAX_HEIGHT))
        .w_full();

        let imported_ids = run.imported_match_ids();
        let warning_rows = run.rows_with_warnings_count();
        let filter_chips = (!run.rows.is_empty()).then(|| {
            let filters = [
                (
                    ImportRowFilter::All,
                    "library-import-filter-all",
                    format!(
                        "{} ({})",
                        I18n::t(locale, "library", "importFilterAll"),
                        run.rows.len()
                    ),
                ),
                (
                    ImportRowFilter::Failed,
                    "library-import-filter-failed",
                    format!("{} ({})", I18n::t(locale, "library", "failed"), run.failed),
                ),
                (
                    ImportRowFilter::Warnings,
                    "library-import-filter-warnings",
                    format!(
                        "{} ({})",
                        I18n::t(locale, "library", "warningsFilter"),
                        warning_rows
                    ),
                ),
                (
                    ImportRowFilter::Duplicates,
                    "library-import-filter-duplicates",
                    format!(
                        "{} ({})",
                        I18n::t(locale, "library", "duplicates"),
                        run.duplicates
                    ),
                ),
            ];
            let mut strip = div().h_flex().items_center().flex_wrap().gap(px(4.0));
            for (kind, id, label) in filters {
                let active = run.filter == kind;
                let ent = entity.clone();
                strip = strip.child(
                    gpui_kit::base::Button::new(id)
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(if active { p.accent } else { p.border })
                        .bg(if active { p.selected } else { p.surface })
                        .text_micro()
                        .text_color(if active { p.accent } else { p.muted })
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            ent.update(cx, |this, cx| {
                                if let Some(run) = &mut this.import_run {
                                    run.filter = kind;
                                    this.import_result_list.reset(0);
                                    cx.notify();
                                }
                            });
                        })
                        .child(label),
                );
            }
            strip
        });

        div()
            .id("library-import-run-panel")
            .test_support()
            .v_flex()
            .gap(px(8.0))
            .p(px(12.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface_alt)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .v_flex()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_label()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(format!("{} · {}", heading, run.destination_name)),
                            )
                            .child(div().text_meta().text_color(p.muted).child(counts)),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(
                                !run.running && !imported_ids.is_empty() && self.facade.is_some(),
                                |el| {
                                    let ent = entity.clone();
                                    let count = imported_ids.len();
                                    let ids = imported_ids.clone();
                                    el.child(
                                        ActionButton::new("library-import-analyze-btn")
                                            .icon(ActionIconName::Analysis)
                                            .label(I18n::format(
                                                locale,
                                                "library",
                                                "analyzeImported",
                                                &[("count", Param::from(count as i64))],
                                            ))
                                            .primary()
                                            .palette(p)
                                            .on_click(move |_, _, cx| {
                                                let ids = ids.clone();
                                                ent.update(cx, |this, cx| {
                                                    this.start_bulk_analysis(ids, cx);
                                                });
                                            }),
                                    )
                                },
                            )
                            .when(run.running, |el| {
                                let ent = entity.clone();
                                el.child(
                                    ActionButton::new("library-import-stop-btn")
                                        .icon(ActionIconName::Cancel)
                                        .label(if run.stopping {
                                            I18n::t(locale, "library", "importStopping")
                                        } else {
                                            I18n::t(locale, "library", "importStop")
                                        })
                                        .variant(ActionButtonVariant::Danger)
                                        .disabled(run.stopping)
                                        .palette(p)
                                        .on_click(move |_, _, cx| {
                                            ent.update(cx, |this, cx| {
                                                if let Some(run) = &mut this.import_run {
                                                    run.request_stop();
                                                    cx.notify();
                                                }
                                            });
                                        }),
                                )
                            })
                            .when(!run.running, |el| {
                                let ent = entity.clone();
                                el.child(
                                    ActionButton::new("library-import-dismiss-btn")
                                        .icon(ActionIconName::Close)
                                        .tooltip(I18n::t(locale, "library", "close"))
                                        .variant(ActionButtonVariant::Ghost)
                                        .dense_nav()
                                        .palette(p)
                                        .on_click(move |_, _, cx| {
                                            ent.update(cx, |this, cx| {
                                                this.import_run = None;
                                                cx.notify();
                                            });
                                        }),
                                )
                            }),
                    ),
            )
            .when(run.total > 0, |el| {
                el.child(
                    gpui_kit::component::progress::Progress::new("library-import-progress")
                        .value(pct)
                        .color(if run.failed > 0 {
                            p.warning_text
                        } else {
                            p.accent
                        })
                        .w_full()
                        .h(px(6.0)),
                )
            })
            .when_some(run.error.clone(), |el, err| {
                el.child(
                    StatusBanner::new("library-import-error-banner", BannerKind::Error, err)
                        .palette(p),
                )
            })
            .when(skipped_total > 0, |el| {
                el.child(div().text_meta().text_color(p.muted).child(I18n::format(
                    locale,
                    "library",
                    "importSkipped",
                    &[("count", Param::from(skipped_total as i64))],
                )))
            })
            .when_some(filter_chips, |el, strip| el.child(strip))
            .when(has_filtered_rows, |el| el.child(rows_list))
    }
}

/// Renders a list of [`ImportWarning`] entries.
pub(super) fn render_import_warning_list(
    warnings: &[ImportWarning],
    p: NeonPalette,
    locale: Locale,
) -> impl IntoElement {
    let mut list = div()
        .id("library-import-warnings")
        .test_support()
        .v_flex()
        .gap(px(4.0))
        .p(px(8.0))
        .rounded(px(6.0))
        .bg(p.warning_bg)
        .border_1()
        .border_color(p.border)
        .child(
            div()
                .h_flex()
                .items_center()
                .gap(px(6.0))
                .child(action_icon(ActionIconName::Warning, 13.0, p.warning_text))
                .child(
                    div()
                        .text_meta()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.warning_text)
                        .child(I18n::format(
                            locale,
                            "library",
                            "importNotesCount",
                            &[("count", Param::from(warnings.len() as i64))],
                        )),
                ),
        );

    for warning in warnings {
        list = list.child(
            div()
                .text_meta()
                .text_color(p.warning_text)
                .whitespace_normal()
                .child(format!("• {}", format_import_warning(warning, locale))),
        );
    }

    list
}
