//! Dense Match Library toolbar, column picker popover, batch action bar,
//! horizontally & vertically scrollable match table (15 toggleable / reorderable
//! / resizable columns + 3 dynamic Position-ID occurrence columns), and
//! [`NumberedSearchPagination`].

use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, EmptyState, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::pagination::{NumberedSearchPagination, rows_per_page};
use crate::workspaces::library::LibraryWorkspace;
use crate::workspaces::library::dialogs::BatchDialogKind;
use crate::workspaces::library::state::{
    ColumnLayoutState, clone_database_match, format_library_analysis_status, resumable_session_id,
};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    base::StyledExt,
    component::{Disableable, checkbox::Checkbox},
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
        let has_occurrences = self.applied_filters.has_position_filter();
        let count_text = format!(
            "{} {}",
            I18n::t(locale, "library", "resultsLabel"),
            self.total_matches.unwrap_or(self.matches.len() as i64)
        );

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
                    .when(self.offers_compact_columns(), |el| {
                        el.child(
                            ActionButton::new("library-secondary-columns")
                                .label(I18n::t(
                                    locale,
                                    "library",
                                    if self.expand_columns {
                                        "compactColumns"
                                    } else {
                                        "moreColumns"
                                    },
                                ))
                                .palette(p)
                                .on_click(cx.listener(|ws, _, _, cx| {
                                    ws.expand_columns = !ws.expand_columns;
                                    ws.sync_match_table(crate::i18n::current_locale(cx), cx);
                                    cx.notify();
                                })),
                        )
                    })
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
                        let ent_toggle = entity.clone();
                        let ent_dismiss = entity.clone();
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
                                .border_color(if self.show_bulk_queue_popover {
                                    p.accent
                                } else {
                                    p.border
                                })
                                .text_meta()
                                .text_color(if has_errors {
                                    p.warning_text
                                } else if finished {
                                    p.success_text
                                } else {
                                    p.accent
                                })
                                .child(
                                    gpui_kit::base::Button::new("library-bulk-progress-toggle")
                                        .cursor_pointer()
                                        .on_click(move |_, _, cx| {
                                            ent_toggle.update(cx, |this, cx| {
                                                this.show_bulk_queue_popover =
                                                    !this.show_bulk_queue_popover;
                                                cx.notify();
                                            });
                                        })
                                        .child(badge),
                                )
                                .when(finished, |inner| {
                                    inner.child(
                                        gpui_kit::base::Button::new(
                                            "library-bulk-progress-dismiss",
                                        )
                                        .accessibility_label(I18n::t(locale, "library", "close"))
                                        .cursor_pointer()
                                        .on_click(move |_, _, cx| {
                                            ent_dismiss.update(cx, |this, cx| {
                                                this.show_bulk_queue_popover = false;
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
                    .flex_wrap()
                    .child(
                        ActionButton::new("library-insights")
                            .label(I18n::t(locale, "library", "libraryInsights"))
                            .palette(p)
                            .disabled(self.facade.is_none())
                            .on_click(cx.listener(|ws, _, _, cx| ws.toggle_insights(cx))),
                    )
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
                        crate::ui::panel_toggle(
                            "library-columns-picker-btn",
                            I18n::t(locale, "library", "columns"),
                            Some(ActionIconName::Settings),
                            self.show_column_picker,
                        )
                        .on_click(move |_, _, cx| {
                            ent.update(cx, |this, cx| {
                                this.show_column_picker = !this.show_column_picker;
                                cx.notify();
                            });
                        })
                    })
                    .child({
                        let ent = entity.clone();
                        ActionButton::new("library-manage-tags")
                            .icon(ActionIconName::Tags)
                            .label(I18n::t(locale, "annotation", "manageTags"))
                            .dense_nav()
                            .palette(p)
                            .disabled(self.facade.is_none())
                            .on_click(move |_, window, cx| {
                                let Some(facade) = ent.read(cx).facade.clone() else {
                                    return;
                                };
                                let parent = ent.clone();
                                crate::ui::tags::open_tag_manager(
                                    facade,
                                    move |cx| {
                                        parent.update(cx, |view, cx| {
                                            view.refresh_on_library_mutated(cx)
                                        });
                                    },
                                    window,
                                    cx,
                                );
                            })
                    })
                    .child({
                        let ent = entity.clone();
                        crate::ui::panel_toggle(
                            "library-inspector-toggle-btn",
                            I18n::t(locale, "library", "matchInspector"),
                            Some(ActionIconName::View),
                            self.inspector_open,
                        )
                        .on_click(move |_, _, cx| {
                            ent.update(cx, |this, cx| this.toggle_inspector(cx));
                        })
                    })
                    .child({
                        let ent = entity.clone();
                        ActionButton::new("library-refresh-btn")
                            .icon(ActionIconName::Refresh)
                            .tooltip(I18n::t(locale, "library", "refresh"))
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
            .when(
                self.insights_task.is_some() || self.insights.is_some(),
                |el| el.child(self.render_insights(p, locale)),
            )
            .when_some(self.preparation_progress, |el, (done, total)| {
                el.child(
                    ActionButton::new("library-cancel-prepare")
                        .palette(p)
                        .label(format!(
                            "{} · {done}/{total} · {}",
                            I18n::t(locale, "library", "preparing"),
                            I18n::t(locale, "library", "stopBatch")
                        ))
                        .on_click(cx.listener(|ws, _, _, cx| {
                            ws.bulk_preparation = None;
                            ws.preparation_progress = None;
                            cx.notify();
                        })),
                )
            })
            .when(self.show_bulk_queue_popover, |el| {
                el.child(self.render_bulk_queue_popover(p, locale, cx))
            })
            .when(self.show_column_picker, |el| {
                el.child(self.render_column_picker_popover(p, locale, cx))
            })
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

    fn render_bulk_queue_popover(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity();
        let jobs = self.bulk_tracker.jobs_in_scope(self.selected_database_id);
        let active_ids = self
            .bulk_tracker
            .active_jobs_in_scope(self.selected_database_id);
        let failed_match_ids = self
            .bulk_tracker
            .failed_match_ids(self.selected_database_id);

        let mut rows = div()
            .id("library-bulk-queue-rows")
            .v_flex()
            .gap(px(4.0))
            .max_h(px(220.0))
            .overflow_y_scroll();

        for (idx, job) in jobs.iter().enumerate() {
            let job_id = job.id;
            let is_active = matches!(job.status.as_str(), "queued" | "running" | "loading");
            let match_title = job
                .match_id
                .and_then(|mid| {
                    self.bulk_tracker
                        .match_label(mid)
                        .map(str::to_owned)
                        .or_else(|| {
                            self.matches
                                .iter()
                                .find(|m| m.id == mid)
                                .map(|m| format!("#{} · {} — {}", m.match_no, m.white, m.black))
                        })
                })
                .unwrap_or_else(|| job.id.to_string());
            let status_text = if job.status == "running" {
                format!(
                    "{} · {}% ({}/{})",
                    format_library_analysis_status(Some(&job.status), locale),
                    job.progress,
                    job.completed_games,
                    job.total_games
                )
            } else {
                format_library_analysis_status(Some(&job.status), locale).to_string()
            };
            let status_color = match job.status.as_str() {
                "completed" => p.success_text,
                "failed" => p.danger_text,
                "running" | "queued" => p.accent,
                _ => p.muted,
            };
            let ent_cancel = entity.clone();

            rows = rows.child(
                div()
                    .id(SharedString::from(format!("library-bulk-job-row-{idx}")))
                    .v_flex()
                    .gap(px(2.0))
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(5.0))
                    .bg(p.surface_alt)
                    .border_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_meta()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.text)
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(match_title),
                            )
                            .child(
                                div()
                                    .text_micro()
                                    .tabular_nums()
                                    .text_color(status_color)
                                    .child(status_text),
                            )
                            .when(is_active && self.facade.is_some(), |el| {
                                el.child(
                                    ActionButton::new(SharedString::from(format!(
                                        "library-bulk-cancel-job-{idx}"
                                    )))
                                    .icon(ActionIconName::Cancel)
                                    .tooltip(I18n::t(locale, "library", "cancelJob"))
                                    .variant(ActionButtonVariant::Danger)
                                    .dense_nav()
                                    .palette(p)
                                    .on_click(
                                        move |_, _, cx| {
                                            ent_cancel.update(cx, |this, cx| {
                                                this.cancel_bulk_jobs(vec![job_id], cx);
                                            });
                                        },
                                    ),
                                )
                            }),
                    )
                    .when_some(
                        job.error.as_deref().filter(|s| !s.trim().is_empty()),
                        |el, err| {
                            el.child(
                                div()
                                    .text_micro()
                                    .text_color(p.danger_text)
                                    .whitespace_normal()
                                    .child(crate::i18n::format_job_error_text(locale, err)),
                            )
                        },
                    ),
            );
        }

        div()
            .id("library-bulk-queue-popover")
            .test_support()
            .v_flex()
            .gap(px(8.0))
            .p(px(10.0))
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
                            .text_label()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(I18n::t(locale, "library", "bulkAnalysisQueue")),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(
                                !failed_match_ids.is_empty() && self.facade.is_some(),
                                |el| {
                                    let ent = entity.clone();
                                    let ids = failed_match_ids.clone();
                                    el.child(
                                        ActionButton::new("library-bulk-queue-retry-failed")
                                            .icon(ActionIconName::Refresh)
                                            .label(I18n::t(locale, "library", "retryAnalysis"))
                                            .palette(p)
                                            .on_click(move |_, _, cx| {
                                                let ids = ids.clone();
                                                ent.update(cx, |this, cx| {
                                                    this.show_bulk_queue_popover = false;
                                                    this.start_bulk_analysis(ids, cx);
                                                });
                                            }),
                                    )
                                },
                            )
                            .when(!active_ids.is_empty() && self.facade.is_some(), |el| {
                                let ent = entity.clone();
                                let ids = active_ids.clone();
                                el.child(
                                    ActionButton::new("library-bulk-queue-cancel-all")
                                        .icon(ActionIconName::Cancel)
                                        .label(I18n::t(locale, "library", "cancelAllJobs"))
                                        .variant(ActionButtonVariant::Danger)
                                        .palette(p)
                                        .on_click(move |_, _, cx| {
                                            let ids = ids.clone();
                                            ent.update(cx, |this, cx| {
                                                this.cancel_bulk_jobs(ids, cx);
                                            });
                                        }),
                                )
                            })
                            .child({
                                let ent = entity.clone();
                                ActionButton::new("library-bulk-queue-close")
                                    .icon(ActionIconName::Close)
                                    .tooltip(I18n::t(locale, "library", "close"))
                                    .variant(ActionButtonVariant::Ghost)
                                    .dense_nav()
                                    .palette(p)
                                    .on_click(move |_, _, cx| {
                                        ent.update(cx, |this, cx| {
                                            this.show_bulk_queue_popover = false;
                                            cx.notify();
                                        });
                                    })
                            }),
                    ),
            )
            .child(rows)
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
            let ent_left = entity.clone();
            let ent_right = entity.clone();
            let width_button = |action: &str, label: &str, symbol: &'static str, delta: i32| {
                let owner = entity.clone();
                gpui_kit::base::Button::new(SharedString::from(format!(
                    "library-col-{action}-{}",
                    col.id()
                )))
                .accessibility_label(I18n::format(
                    locale,
                    "library",
                    label,
                    &[("column", col.picker_label(locale).into())],
                ))
                .tab_index(0)
                .focus_visible(move |style| style.bg(p.accent).text_color(p.surface))
                .px(px(3.0))
                .text_meta()
                .text_color(p.muted)
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    owner.update(cx, |this, cx| {
                        this.columns.adjust_width(col, delta);
                        this.persist_library_prefs(cx);
                        cx.notify();
                    });
                })
                .child(symbol)
            };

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
                        Checkbox::new(SharedString::from(format!(
                            "library-col-toggle-{}",
                            col.id()
                        )))
                        .label(col.picker_label(locale))
                        .checked(visible)
                        .disabled(cannot_hide)
                        .on_change(cx.listener(
                            move |this, &checked, _, cx| {
                                this.columns.toggle_visible(col, checked);
                                this.persist_library_prefs(cx);
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        gpui_kit::base::Button::new(SharedString::from(format!(
                            "library-col-left-{}",
                            col.id()
                        )))
                        .disabled(idx == 0)
                        .accessibility_label(I18n::format(
                            locale,
                            "library",
                            "moveColumnLeft",
                            &[("column", col.picker_label(locale).into())],
                        ))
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
                        gpui_kit::base::Button::new(SharedString::from(format!(
                            "library-col-right-{}",
                            col.id()
                        )))
                        .disabled(idx == last_idx)
                        .accessibility_label(I18n::format(
                            locale,
                            "library",
                            "moveColumnRight",
                            &[("column", col.picker_label(locale).into())],
                        ))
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
                    .child(width_button("shrink", "narrowColumn", "−", -RESIZE_STEP_PX))
                    .child(
                        div()
                            .text_micro()
                            .tabular_nums()
                            .text_color(p.muted)
                            .child(format!("{width}")),
                    )
                    .child(width_button("grow", "widenColumn", "+", RESIZE_STEP_PX)),
            );
        }

        div()
            .id("library-columns-popover")
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(
                        [
                            ("", "customView"),
                            ("review", "reviewQueue"),
                            ("organize", "organizeView"),
                        ]
                        .map(|(layout, label)| {
                            gpui_kit::base::Button::new(SharedString::from(format!(
                                "library-layout-{label}"
                            )))
                            .tab_index(0)
                            .text_meta()
                            .text_color(if self.layout == layout {
                                p.accent
                            } else {
                                p.text
                            })
                            .rounded(px(4.))
                            .bg(p.surface_alt)
                            .p(px(6.))
                            .cursor_pointer()
                            .child(I18n::t(locale, "library", label))
                            .on_click(cx.listener(move |ws, _, _, cx| ws.switch_layout(layout, cx)))
                        }),
                    )
                    .child(
                        ActionButton::new("library-pr-threshold")
                            .label(format!(
                                "PR ≥ {}",
                                if self.emphasize_pr == 0 {
                                    "—".to_string()
                                } else {
                                    self.emphasize_pr.to_string()
                                }
                            ))
                            .tooltip(I18n::t(locale, "library", "emphasizePr"))
                            .palette(p)
                            .on_click(cx.listener(|ws, _, _, cx| {
                                ws.emphasize_pr = match ws.emphasize_pr {
                                    0 => 5,
                                    5 => 8,
                                    8 => 12,
                                    _ => 0,
                                };
                                ws.persist_library_prefs(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        ActionButton::new("library-luck-bars")
                            .label(format!(
                                "{} {}",
                                if self.luck_bars { "✓" } else { "○" },
                                I18n::t(locale, "library", "luckBars")
                            ))
                            .palette(p)
                            .on_click(cx.listener(|ws, _, _, cx| {
                                ws.luck_bars = !ws.luck_bars;
                                ws.persist_library_prefs(cx);
                                cx.notify();
                            })),
                    ),
            )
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
        let single = self.selection.single().map(clone_database_match);
        let resume_session = single.as_ref().and_then(resumable_session_id);
        let (analyzable, unavailable_count) = self.selection.partition_analyzable();
        let can_mutate = self.selection.can_mutate_membership() && self.facade.is_some();
        let can_delete = self.selection.can_delete() && self.facade.is_some();
        let can_copy = self.selection.can_copy() && self.facade.is_some();
        let can_export = self.selection.can_export() && self.facade.is_some();
        let can_tags = self.facade.is_some();

        let hidden = self
            .selection
            .items()
            .iter()
            .filter(|row| !self.matches.iter().any(|m| m.id == row.id))
            .count();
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
            .border_color(p.accent)
            .bg(p.selected)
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
                            .child(format!(
                                "{selected_label} · {hidden} {}",
                                I18n::t(locale, "library", "hiddenCount")
                            )),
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
                    .child(
                        ActionButton::new("library-compare-selection")
                            .palette(p)
                            .label(I18n::t(locale, "library", "compareSelected"))
                            .on_click(cx.listener(|ws, _, _, cx| {
                                ws.show_selection = !ws.show_selection;
                                ws.comparison.clear();
                                cx.notify();
                            })),
                    )
                    .when_some(
                        single
                            .as_ref()
                            .filter(|m| resume_session.is_none() && !m.play_paused),
                        |bar, m| {
                            let m = clone_database_match(m);
                            let ent = entity.clone();
                            bar.child(
                                ActionButton::new("library-batch-open-btn")
                                    .icon(ActionIconName::Open)
                                    .label(I18n::t(locale, "workspace", "openMatch"))
                                    .palette(p)
                                    .on_click(move |_, _, cx| {
                                        ent.update(cx, |this, cx| this.open_library_match(&m, cx));
                                    }),
                            )
                        },
                    )
                    .when_some(resume_session, |bar, session_id| {
                        let ent = entity.clone();
                        bar.child(
                            ActionButton::new("library-batch-resume-btn")
                                .icon(ActionIconName::Resume)
                                .label(I18n::t(locale, "library", "resumePlay"))
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    ent.update(cx, |this, cx| {
                                        this.emit_resume_play(session_id, cx)
                                    });
                                }),
                        )
                    })
                    .child({
                        let ent = entity.clone();
                        ActionButton::new("library-batch-edit-btn")
                            .icon(ActionIconName::Edit)
                            .label(I18n::t(
                                locale,
                                "library",
                                if single.is_some() {
                                    "editMatch"
                                } else {
                                    "editSelectedMatches"
                                },
                            ))
                            .disabled(
                                self.facade.is_none()
                                    || self.selection.items().iter().any(|m| !m.source_available),
                            )
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent.update(cx, |this, cx| this.open_match_editor(window, cx));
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
                            .disabled(!can_copy)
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
                                let ws = ent.read(cx);
                                let Some(facade) = ws.facade.clone() else {
                                    return;
                                };
                                let matches = ws
                                    .selection
                                    .items()
                                    .iter()
                                    .map(|m| (m.id, m.filename.clone()))
                                    .collect();
                                let library = ent.clone();
                                crate::ui::match_export::open_match_export(
                                    matches,
                                    facade,
                                    window,
                                    cx,
                                    move |path, cx| {
                                        library.update(cx, |ws, cx| {
                                            ws.last_batch_banner =
                                                Some(super::BatchResult::Export(path));
                                            cx.notify();
                                        });
                                    },
                                );
                            })
                    })
                    .child({
                        let ent = entity.clone();
                        ActionButton::new("library-batch-delete-btn")
                            .icon(ActionIconName::Delete)
                            .label(I18n::t(locale, "library", "delete"))
                            .variant(ActionButtonVariant::Danger)
                            .disabled(!can_delete)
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
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent.update(cx, |this, cx| {
                                    this.selection.clear();
                                    this.sync_match_rows(cx);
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
        let has_occurrences = self.applied_filters.has_position_filter();
        let total_pages = self
            .total_matches
            .map(|t| (t.max(0) as usize).div_ceil(self.page_size))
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
            let has_filters = self.applied_filters.has_active_filters();
            let in_single_db = self.selected_database_id.is_some();
            let ent_clear = entity.clone();
            let ent_all = entity.clone();
            let ent_import = entity.clone();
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
                .when(!has_filters && self.facade.is_some(), |el| {
                    el.child(
                        ActionButton::new("library-empty-import-btn")
                            .icon(ActionIconName::Import)
                            .label(I18n::t(locale, "app", "app.importPlain"))
                            .primary()
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent_import.update(cx, |this, cx| {
                                    this.prompt_import_files(cx);
                                });
                            }),
                    )
                })
                .when(in_single_db, |el| {
                    el.child(
                        ActionButton::new("library-empty-all-dbs-btn")
                            .icon(ActionIconName::Deck)
                            .label(I18n::t(locale, "library", "searchAllDatabases"))
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent_all.update(cx, |this, cx| this.select_database(None, cx));
                            }),
                    )
                });
            let desc = if self.facade.is_none() {
                I18n::t(locale, "library", "openLibraryToBrowse").to_owned()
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
            self.match_table_host
                .clone()
                .cached(
                    gpui_kit::StyleRefinement::default()
                        .w_full()
                        .flex_1()
                        .min_h(px(0.0)),
                )
                .into_any_element()
        };

        let footer = div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .pt(px(2.0))
            .child(rows_per_page(
                "library-match-page-size",
                self.page_size,
                p,
                cx,
                cx.listener(|this, &size, _, cx| this.set_page_size(size, cx)),
            ))
            .when(total_pages > 1 || self.page > 1, |el| {
                el.child(
                    NumberedSearchPagination::new(
                        "library-table-pagination",
                        self.page,
                        total_pages,
                    )
                    .disabled(self.loading_matches)
                    .palette(p)
                    .on_select(move |target_page, _, cx| {
                        entity.update(cx, |this, cx| this.go_to_page(target_page, cx));
                    }),
                )
            });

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
            .when(self.show_selection && !self.selection.is_empty(), |el| {
                el.child(self.render_selected(p, locale, cx))
            })
            .when_some(self.action_notice.as_ref(), |el, msg| {
                el.child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(8.))
                        .text_meta()
                        .child(msg.clone())
                        .child(
                            ActionButton::new("library-dismiss-action")
                                .icon(ActionIconName::Close)
                                .palette(p)
                                .on_click(cx.listener(|ws, _, _, cx| {
                                    ws.action_notice = None;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when(!self.selection.is_empty(), |el| {
                el.child(self.render_batch_bar(p, locale, cx))
            })
            .child(footer)
    }
}
