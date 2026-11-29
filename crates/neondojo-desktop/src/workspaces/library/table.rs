//! Dense Match Library toolbar, column picker popover, batch action bar,
//! horizontally & vertically scrollable match table (15 toggleable / reorderable
//! / resizable columns + 3 dynamic Position-ID occurrence columns), and
//! [`NumberedSearchPagination`].

use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, EmptyState, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::pagination::NumberedSearchPagination;
use crate::workspaces::library::LibraryWorkspace;
use crate::workspaces::library::dialogs::BatchDialogKind;
use crate::workspaces::library::state::{
    ColumnLayoutState, PAGE_SIZE, clone_database_match, database_display_name, resumable_session_id,
};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    base::StyledExt,
    component::{Sizable, table::DataTable},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo_i18n::{I18n, Locale, Param};

const RESIZE_STEP_PX: i32 = 20;

impl LibraryWorkspace {
    pub(super) fn render_toolbar_and_batch_bar(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity();
        let has_occurrences = self.filters.has_position_filter();
        let active_db_label = self
            .selected_database_id
            .and_then(|id| self.databases.iter().find(|d| d.id == id))
            .map(|db| database_display_name(db, locale))
            .unwrap_or_else(|| I18n::t(locale, "library", "allDatabases").to_string());

        let count_text = match self.total_matches {
            Some(total) => format!("{active_db_label} · {total}"),
            None => format!("{active_db_label} · {}", self.matches.len()),
        };

        let hidden_sort_badge = self
            .columns
            .is_sort_column_hidden(&self.sort, has_occurrences)
            .then(|| {
                let col_name = ColumnLayoutState::sort_label(&self.sort, locale);
                let dir_name = self.direction.label(locale);
                I18n::format(
                    locale,
                    "library",
                    "sortedBy",
                    &[
                        ("column", Param::from(col_name.as_str())),
                        ("direction", Param::from(dir_name)),
                    ],
                )
            });

        let bulk_progress_badge = self
            .bulk_tracker
            .scope_progress(self.selected_database_id)
            .map(|progress| {
                let has_errors = progress.failed > 0 || progress.missing > 0;
                if progress.loading {
                    return (
                        I18n::t(locale, "library", "loading").to_string(),
                        has_errors,
                    );
                }
                let mut label = I18n::format(
                    locale,
                    "library",
                    "bulkAnalysisProgress",
                    &[
                        ("completed", Param::from(progress.completed as i64)),
                        ("total", Param::from(progress.total as i64)),
                    ],
                );
                for (key, count) in [("failed", progress.failed), ("notFound", progress.missing)] {
                    if count > 0 {
                        let count = neondojo_i18n::format_uint(locale, count as u64);
                        label
                            .push_str(&format!(" · {} ({count})", I18n::t(locale, "library", key)));
                    }
                }
                (label, has_errors)
            });

        let toolbar = div()
            .id("library-toolbar")
            .test_support()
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
                        div()
                            .text_label()
                            .font_weight(FontWeight::SEMIBOLD)
                            .tabular_nums()
                            .text_color(p.text)
                            .child(count_text),
                    )
                    .when_some(hidden_sort_badge, |el, badge| {
                        el.child(
                            div()
                                .id("library-hidden-sort-badge")
                                .test_support()
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded(px(5.0))
                                .bg(p.warning_bg)
                                .border_1()
                                .border_color(p.border)
                                .text_meta()
                                .text_color(p.warning_text)
                                .child(badge),
                        )
                    })
                    .when_some(bulk_progress_badge, |el, (badge, has_errors)| {
                        let finished = !self.bulk_tracker.has_active_jobs();
                        let ent = entity.clone();
                        el.child(
                            div()
                                .id("library-bulk-progress-pill")
                                .test_support()
                                .h_flex()
                                .items_center()
                                .gap(px(6.0))
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded(px(5.0))
                                .bg(if has_errors {
                                    p.warning_bg
                                } else if finished {
                                    p.success_bg
                                } else {
                                    p.selected
                                })
                                .border_1()
                                .border_color(p.border)
                                .text_meta()
                                .text_color(if has_errors {
                                    p.warning_text
                                } else if finished {
                                    p.success_text
                                } else {
                                    p.accent
                                })
                                .child(badge)
                                .when(finished, |inner| {
                                    inner.child(
                                        div()
                                            .id("library-bulk-progress-dismiss")
                                            .cursor_pointer()
                                            .on_click(move |_, _, cx| {
                                                ent.update(cx, |this, cx| {
                                                    this.bulk_tracker.dismiss_if_finished();
                                                    this.persist_library_prefs(cx);
                                                    cx.notify();
                                                });
                                            })
                                            .child("×"),
                                    )
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .when(self.columns.has_custom_widths(), |el| {
                        let ent = entity.clone();
                        el.child(
                            ActionButton::new("library-reset-widths-btn")
                                .icon(ActionIconName::Reset)
                                .label(I18n::t(locale, "library", "resetColumnWidths"))
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    ent.update(cx, |this, cx| {
                                        this.columns.reset_widths();
                                        this.persist_library_prefs(cx);
                                        cx.notify();
                                    });
                                }),
                        )
                    })
                    .child({
                        let ent = entity.clone();
                        ActionButton::new("library-columns-picker-btn")
                            .icon(ActionIconName::Settings)
                            .label(I18n::t(locale, "library", "columns"))
                            .active(self.show_column_picker)
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent.update(cx, |this, cx| {
                                    this.show_column_picker = !this.show_column_picker;
                                    cx.notify();
                                });
                            })
                    })
                    .child({
                        let ent = entity.clone();
                        ActionButton::new("library-refresh-btn")
                            .icon(ActionIconName::Refresh)
                            .tooltip(I18n::t(locale, "workspace", "retry"))
                            .dense_nav()
                            .palette(p)
                            .disabled(self.facade.is_none() || self.loading_matches)
                            .on_click(move |_, _, cx| {
                                ent.update(cx, |this, cx| {
                                    this.reload_all(cx);
                                });
                            })
                    }),
            );

        div()
            .v_flex()
            .gap(px(8.0))
            .child(toolbar)
            .when(self.show_column_picker, |el| {
                el.child(self.render_column_picker_popover(p, locale, cx))
            })
            .child(self.render_batch_bar(p, locale, cx))
            .when_some(self.last_batch_banner.as_ref(), |el, result| {
                let (kind, msg) = match result {
                    super::BatchResult::Actions(summary) => (
                        if summary.has_failures() {
                            BannerKind::Warning
                        } else {
                            BannerKind::Success
                        },
                        summary.format_message(locale),
                    ),
                    super::BatchResult::Export(path) => (
                        BannerKind::Success,
                        format!(
                            "{}: {}",
                            I18n::t(locale, "library", "export"),
                            path.display()
                        ),
                    ),
                };
                let ent = entity.clone();
                el.child(
                    StatusBanner::new("library-batch-result-banner", kind, msg)
                        .palette(p)
                        .on_dismiss(move |_, _, cx| {
                            ent.update(cx, |this, cx| {
                                this.last_batch_banner = None;
                                cx.notify();
                            });
                        }),
                )
            })
    }

    fn render_column_picker_popover(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity();
        let ordered = self.columns.order().to_vec();
        let visible_count = self.columns.ordered_visible().len();
        let last_idx = ordered.len().saturating_sub(1);

        let mut list = div().flex().flex_row().flex_wrap().gap(px(6.0));
        for (idx, col) in ordered.into_iter().enumerate() {
            let visible = self.columns.is_visible(col);
            let cannot_hide = visible && visible_count <= 1;
            let width = self.columns.width_of(col);
            let ent_toggle = entity.clone();
            let ent_left = entity.clone();
            let ent_right = entity.clone();
            let ent_shrink = entity.clone();
            let ent_grow = entity.clone();

            list = list.child(
                div()
                    .id(SharedString::from(format!("library-col-pick-{}", col.id())))
                    .test_support()
                    .h_flex()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(if visible { p.accent } else { p.border })
                    .bg(if visible { p.selected } else { p.surface_alt })
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "library-col-toggle-{}",
                                col.id()
                            )))
                            .test_support()
                            .h_flex()
                            .items_center()
                            .gap(px(5.0))
                            .when(!cannot_hide, |el| {
                                el.cursor_pointer().on_click(move |_, _, cx| {
                                    ent_toggle.update(cx, |this, cx| {
                                        this.columns.toggle_visible(col, !visible);
                                        this.persist_library_prefs(cx);
                                        cx.notify();
                                    });
                                })
                            })
                            .child(
                                div()
                                    .text_meta()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if visible { p.accent } else { p.muted })
                                    .child(if visible { "✓" } else { "○" }),
                            )
                            .child(
                                div()
                                    .text_label()
                                    .text_color(if visible { p.text } else { p.muted })
                                    .child(col.picker_label(locale)),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("library-col-left-{}", col.id())))
                            .test_support()
                            .px(px(3.0))
                            .rounded(px(3.0))
                            .text_meta()
                            .text_color(if idx > 0 { p.muted } else { p.compact_disabled })
                            .when(idx > 0, |el| {
                                el.cursor_pointer()
                                    .hover(move |s| s.bg(p.surface))
                                    .on_click(move |_, _, cx| {
                                        ent_left.update(cx, |this, cx| {
                                            this.columns.move_column(col, -1);
                                            this.persist_library_prefs(cx);
                                            cx.notify();
                                        });
                                    })
                            })
                            .child("←"),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "library-col-right-{}",
                                col.id()
                            )))
                            .test_support()
                            .px(px(3.0))
                            .rounded(px(3.0))
                            .text_meta()
                            .text_color(if idx < last_idx {
                                p.muted
                            } else {
                                p.compact_disabled
                            })
                            .when(idx < last_idx, |el| {
                                el.cursor_pointer()
                                    .hover(move |s| s.bg(p.surface))
                                    .on_click(move |_, _, cx| {
                                        ent_right.update(cx, |this, cx| {
                                            this.columns.move_column(col, 1);
                                            this.persist_library_prefs(cx);
                                            cx.notify();
                                        });
                                    })
                            })
                            .child("→"),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "library-col-shrink-{}",
                                col.id()
                            )))
                            .px(px(3.0))
                            .text_meta()
                            .text_color(p.muted)
                            .cursor_pointer()
                            .on_click(move |_, _, cx| {
                                ent_shrink.update(cx, |this, cx| {
                                    this.columns.adjust_width(col, -RESIZE_STEP_PX);
                                    this.persist_library_prefs(cx);
                                    cx.notify();
                                });
                            })
                            .child("−"),
                    )
                    .child(
                        div()
                            .text_micro()
                            .tabular_nums()
                            .text_color(p.muted)
                            .child(format!("{width}")),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("library-col-grow-{}", col.id())))
                            .px(px(3.0))
                            .text_meta()
                            .text_color(p.muted)
                            .cursor_pointer()
                            .on_click(move |_, _, cx| {
                                ent_grow.update(cx, |this, cx| {
                                    this.columns.adjust_width(col, RESIZE_STEP_PX);
                                    this.persist_library_prefs(cx);
                                    cx.notify();
                                });
                            })
                            .child("+"),
                    ),
            );
        }

        div()
            .id("library-columns-popover")
            .test_support()
            .v_flex()
            .gap(px(8.0))
            .p(px(12.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border_strong)
            .bg(p.surface)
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
                                    .child(I18n::t(locale, "library", "chooseColumns")),
                            )
                            .child(div().text_meta().text_color(p.muted).child(I18n::t(
                                locale,
                                "library",
                                "columnSelectionHint",
                            ))),
                    )
                    .child(
                        div()
                            .h_flex()
                            .gap(px(6.0))
                            .child({
                                let ent = entity.clone();
                                ActionButton::new("library-cols-show-all-btn")
                                    .label(I18n::t(locale, "library", "showAllColumns"))
                                    .palette(p)
                                    .on_click(move |_, _, cx| {
                                        ent.update(cx, |this, cx| {
                                            this.columns.show_all();
                                            this.persist_library_prefs(cx);
                                            cx.notify();
                                        });
                                    })
                            })
                            .child({
                                let ent = entity.clone();
                                ActionButton::new("library-cols-default-btn")
                                    .label(I18n::t(locale, "library", "defaultColumns"))
                                    .palette(p)
                                    .on_click(move |_, _, cx| {
                                        ent.update(cx, |this, cx| {
                                            this.columns.reset_defaults();
                                            this.persist_library_prefs(cx);
                                            cx.notify();
                                        });
                                    })
                            }),
                    ),
            )
            .child(list)
    }

    fn render_batch_bar(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity();
        let has_selection = !self.selection.is_empty();
        let single = self.selection.single().map(clone_database_match);
        let resume_session = single.as_ref().and_then(resumable_session_id);
        let (analyzable, unavailable_count) = self.selection.partition_analyzable();
        let can_mutate = self.selection.can_mutate_membership() && self.facade.is_some();
        let can_export = self.selection.can_export() && self.facade.is_some();
        let can_tags = has_selection && self.facade.is_some();

        let selected_label = I18n::format(
            locale,
            "library",
            "selectedMatches",
            &[("count", Param::from(self.selection.len() as i64))],
        );

        div()
            .id("library-batch-bar")
            .test_support()
            .h_flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(8.0))
            .px(px(10.0))
            .py(px(8.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(if has_selection { p.accent } else { p.border })
            .bg(if has_selection {
                p.selected
            } else {
                p.surface_alt
            })
            .child(
                div()
                    .v_flex()
                    .gap(px(1.0))
                    .child(
                        div()
                            .text_label()
                            .font_weight(FontWeight::SEMIBOLD)
                            .tabular_nums()
                            .text_color(p.text)
                            .child(selected_label),
                    )
                    .child(div().text_micro().text_color(p.muted).child(I18n::t(
                        locale,
                        "library",
                        "batchLimit",
                    ))),
            )
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(6.0))
                    .child({
                        let single_open = single.as_ref().map(clone_database_match);
                        let disabled = single_open.is_none()
                            || resume_session.is_some()
                            || single_open.as_ref().is_some_and(|m| m.play_paused);
                        let ent = entity.clone();
                        ActionButton::new("library-batch-open-btn")
                            .icon(ActionIconName::Open)
                            .label(I18n::t(locale, "workspace", "openMatch"))
                            .disabled(disabled)
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                if let Some(m) = &single_open {
                                    let m = clone_database_match(m);
                                    ent.update(cx, |this, cx| this.open_library_match(&m, cx));
                                }
                            })
                    })
                    .child({
                        let ent = entity.clone();
                        ActionButton::new("library-batch-resume-btn")
                            .icon(ActionIconName::Resume)
                            .label(I18n::t(locale, "library", "resumePlay"))
                            .disabled(resume_session.is_none())
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                if let Some(session_id) = resume_session {
                                    ent.update(cx, |this, cx| {
                                        this.emit_resume_play(session_id, cx);
                                    });
                                }
                            })
                    })
                    .child({
                        let single_edit = single.as_ref().map(clone_database_match);
                        let ent = entity.clone();
                        ActionButton::new("library-batch-edit-btn")
                            .icon(ActionIconName::Edit)
                            .label(I18n::t(locale, "library", "editMatch"))
                            .disabled(single_edit.is_none() || self.facade.is_none())
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                if let Some(m) = &single_edit {
                                    let m = clone_database_match(m);
                                    ent.update(cx, |this, cx| {
                                        this.open_edit_match_modal(m, window, cx);
                                    });
                                }
                            })
                    })
                    .child({
                        let analyzable_clone: Vec<_> =
                            analyzable.iter().map(clone_database_match).collect();
                        let ent = entity.clone();
                        ActionButton::new("library-batch-analyze-btn")
                            .icon(ActionIconName::Analysis)
                            .label(format!(
                                "{}…",
                                I18n::t(locale, "library", "analyzeSelection")
                            ))
                            .disabled(analyzable_clone.is_empty() || self.facade.is_none())
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                let matches: Vec<_> =
                                    analyzable_clone.iter().map(clone_database_match).collect();
                                ent.update(cx, |this, cx| {
                                    this.open_bulk_analysis_modal(
                                        matches,
                                        unavailable_count,
                                        window,
                                        cx,
                                    );
                                });
                            })
                    })
                    .child({
                        let ent = entity.clone();
                        ActionButton::new("library-batch-copy-btn")
                            .icon(ActionIconName::Copy)
                            .label(I18n::t(locale, "library", "copy"))
                            .disabled(!can_mutate)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent.update(cx, |this, cx| {
                                    this.open_batch_modal(BatchDialogKind::Copy, window, cx);
                                });
                            })
                    })
                    .child({
                        let ent = entity.clone();
                        ActionButton::new("library-batch-move-btn")
                            .icon(ActionIconName::Move)
                            .label(I18n::t(locale, "library", "move"))
                            .disabled(!can_mutate)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent.update(cx, |this, cx| {
                                    this.open_batch_modal(BatchDialogKind::Move, window, cx);
                                });
                            })
                    })
                    .child({
                        let ent = entity.clone();
                        ActionButton::new("library-batch-tags-btn")
                            .icon(ActionIconName::Tags)
                            .label(I18n::t(locale, "library", "tags"))
                            .disabled(!can_tags)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent.update(cx, |this, cx| {
                                    this.open_batch_modal(BatchDialogKind::Tags, window, cx);
                                });
                            })
                    })
                    .child({
                        let ent = entity.clone();
                        ActionButton::new("library-batch-export-btn")
                            .icon(ActionIconName::Export)
                            .label(I18n::t(locale, "library", "export"))
                            .disabled(!can_export)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent.update(cx, |this, cx| {
                                    this.open_batch_modal(BatchDialogKind::Export, window, cx);
                                });
                            })
                    })
                    .child({
                        let ent = entity.clone();
                        ActionButton::new("library-batch-delete-btn")
                            .icon(ActionIconName::Delete)
                            .label(I18n::t(locale, "library", "delete"))
                            .variant(ActionButtonVariant::Danger)
                            .disabled(!can_mutate)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent.update(cx, |this, cx| {
                                    this.open_batch_modal(BatchDialogKind::Delete, window, cx);
                                });
                            })
                    })
                    .child({
                        let ent = entity.clone();
                        ActionButton::new("library-batch-clear-btn")
                            .icon(ActionIconName::Clear)
                            .tooltip(I18n::t(locale, "library", "clearSelection"))
                            .dense_nav()
                            .disabled(!has_selection)
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent.update(cx, |this, cx| {
                                    this.selection.clear();
                                    cx.notify();
                                });
                            })
                    }),
            )
    }

    pub(super) fn render_match_table_section(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity();
        let has_occurrences = self.filters.has_position_filter();
        let total_pages = self
            .total_matches
            .map(|t| (t.max(0) as usize).div_ceil(PAGE_SIZE))
            .unwrap_or(1)
            .max(1);

        let table_content: AnyElement = if let Some(err) = &self.load_error {
            let ent = entity.clone();
            StatusBanner::new("library-load-error-banner", BannerKind::Error, err.clone())
                .palette(p)
                .on_retry(I18n::t(locale, "workspace", "retry"), move |_, _, cx| {
                    ent.update(cx, |this, cx| this.reload_all(cx));
                })
                .into_any_element()
        } else if self.matches.is_empty() && !self.loading_matches {
            let has_filters = self.filters.has_active_filters();
            let in_single_db = self.selected_database_id.is_some();
            let ent_clear = entity.clone();
            let ent_all = entity.clone();
            let actions = div()
                .h_flex()
                .gap(px(8.0))
                .when(has_filters, |el| {
                    el.child(
                        ActionButton::new("library-empty-clear-filters-btn")
                            .icon(ActionIconName::Clear)
                            .label(I18n::t(locale, "library", "clearFilters"))
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_clear.update(cx, |this, cx| {
                                    this.clear_all_filters(Some(window), cx);
                                });
                            }),
                    )
                })
                .when(in_single_db, |el| {
                    el.child(
                        ActionButton::new("library-empty-all-dbs-btn")
                            .icon(ActionIconName::Deck)
                            .label(I18n::t(locale, "library", "searchAllDatabases"))
                            .primary()
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent_all.update(cx, |this, cx| this.select_database(None, cx));
                            }),
                    )
                });
            let desc = if self.facade.is_none() {
                "Connect to PostgreSQL to browse your match library.".to_string()
            } else {
                I18n::t(locale, "workspace", "databaseDescription").to_string()
            };
            EmptyState::new(
                "library-empty-state",
                I18n::t(locale, "library", "noMatches"),
                desc,
            )
            .icon(ActionIconName::Database)
            .action(actions)
            .palette(p)
            .into_any_element()
        } else {
            self.sync_match_table(locale, cx);
            div()
                .id("library-table-scroll-container")
                .test_support()
                .v_flex()
                .flex_1()
                .min_h(px(0.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface)
                .overflow_hidden()
                .child(
                    DataTable::new(&self.match_table)
                        // Keep the last row's checkbox center above the overlay scrollbar.
                        .with_size(px(36.0))
                        .header_row_height(px(32.0))
                        .accessibility_label(I18n::t(locale, "workspace", "database"))
                        .bordered(false)
                        .stripe(true),
                )
                .into_any_element()
        };

        let ent_page = entity.clone();
        div()
            .v_flex()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(8.0))
            .when(has_occurrences, |el| {
                el.child(div().text_meta().text_color(p.muted).child(I18n::t(
                    locale,
                    "library",
                    "occurrenceSelection",
                )))
            })
            .child(table_content)
            .when(total_pages > 1 || self.page > 1, |el| {
                el.child(
                    div().h_flex().justify_end().pt(px(2.0)).child(
                        NumberedSearchPagination::new(
                            "library-table-pagination",
                            self.page,
                            total_pages,
                        )
                        .disabled(self.loading_matches)
                        .palette(p)
                        .on_select(move |target_page, _, cx| {
                            ent_page.update(cx, |this, cx| {
                                this.go_to_page(target_page, cx);
                            });
                        }),
                    ),
                )
            })
    }
}
