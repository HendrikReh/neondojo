//! Resizable, grouped database sidebar showing:
//! - **All databases**
//! - **Smart collections** (saved library filter presets)
//! - **Collections** (user databases)
//! - **System** (`Unsorted`, `Bot Matches`, `Paused Matches`, `Engine Duels`)
//!
//! Each database row displays match count and per-database analysis coverage (`analyzed/total`).

use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::icons::{ActionIconName, action_icon};
use crate::workspaces::library::LibraryWorkspace;
use crate::workspaces::library::state::{database_display_name, database_tooltip};
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, base::StyledExt,
    component::tooltip::Tooltip, div, prelude::FluentBuilder, px,
};
use neondojo::databases::Database;
use neondojo_i18n::{I18n, Locale, Param};

impl LibraryWorkspace {
    pub(super) fn render_database_sidebar(
        &self,
        p: NeonPalette,
        locale: Locale,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entity = cx.entity();
        let total_matches: i64 = self.databases.iter().map(|d| d.match_count).sum();
        let total_analyzed: i64 = self.databases.iter().map(|d| d.analyzed_count).sum();
        let transparent = gpui_kit::hsla(0.0, 0.0, 0.0, 0.0);

        let all_focus = window
            .use_keyed_state("library-db-all-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();

        let section_heading = |label: &'static str| {
            div()
                .px(px(8.0))
                .pt(px(8.0))
                .pb(px(2.0))
                .text_micro()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted)
                .child(label)
        };

        let render_db_row = |db: &Database,
                             window: &mut gpui_kit::Window,
                             cx: &mut Context<Self>| {
            let db_id = db.id;
            let selected =
                self.selected_database_id == Some(db_id) && self.active_saved_filter_id.is_none();
            let display_name = database_display_name(db, locale);
            let base_tooltip = database_tooltip(db, locale);
            let coverage_tip = (db.match_count > 0).then(|| {
                I18n::format(
                    locale,
                    "library",
                    "analyzedCoverageTooltip",
                    &[
                        ("analyzed", Param::from(db.analyzed_count)),
                        ("total", Param::from(db.match_count)),
                    ],
                )
            });
            let tooltip_text = match (base_tooltip, coverage_tip) {
                (Some(a), Some(b)) => Some(format!("{a} · {b}")),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            };
            let icon = if db.is_system {
                ActionIconName::SystemDatabase
            } else {
                ActionIconName::Database
            };
            let ent = entity.clone();
            let row_id = SharedString::from(format!("library-db-{db_id}"));
            let row_focus = window
                .use_keyed_state(
                    SharedString::from(format!("{row_id}-focus")),
                    cx,
                    |_, cx| cx.focus_handle(),
                )
                .read(cx)
                .clone();
            let count_label = if db.match_count > 0 {
                format!("{}/{}", db.analyzed_count, db.match_count)
            } else {
                "0".to_string()
            };

            gpui_kit::base::Button::new(row_id)
                .tab_stop(true)
                .selected(selected)
                .track_focus(&row_focus)
                .accessibility_label(SharedString::from(format!(
                    "{display_name} ({})",
                    db.match_count
                )))
                .h_flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(transparent)
                .focus_visible(move |s| s.border_2().border_color(p.accent))
                .cursor_pointer()
                .bg(if selected { p.selected } else { p.surface_alt })
                .text_color(if selected { p.accent } else { p.text })
                .hover(move |s| s.bg(p.selected))
                .on_click(move |_, _, cx| {
                    ent.update(cx, |this, cx| this.select_database(Some(db_id), cx));
                })
                .when_some(tooltip_text, |el, tip| {
                    el.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                })
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .flex_1()
                        .min_w(px(0.0))
                        .child(action_icon(
                            icon,
                            14.0,
                            if selected { p.accent } else { p.muted },
                        ))
                        .child(
                            div()
                                .text_label()
                                .font_weight(if selected {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .truncate()
                                .child(display_name),
                        ),
                )
                .child(
                    div()
                        .text_micro()
                        .tabular_nums()
                        .text_color(if selected {
                            p.accent
                        } else if db.match_count > 0 && db.analyzed_count == db.match_count {
                            p.success_text
                        } else {
                            p.muted
                        })
                        .child(count_label)
                        .v_flex()
                        .when(db.match_count > 0, |el| {
                            el.child(
                                div()
                                    .w(px(38.))
                                    .h(px(3.))
                                    .bg(p.border)
                                    .rounded(px(1.5))
                                    .child(
                                        div().h_full().bg(p.accent).w(px(38.
                                            * (db.analyzed_count as f32 / db.match_count as f32)
                                                .clamp(0., 1.))),
                                    ),
                            )
                        }),
                )
        };

        let all_count_label = if total_matches > 0 {
            format!("{total_analyzed}/{total_matches}")
        } else {
            "0".to_string()
        };
        let is_all = self.selected_database_id.is_none() && self.active_saved_filter_id.is_none();
        let ent_all = entity.clone();
        let all_label = I18n::t(locale, "library", "allDatabases");
        let all_tip = (total_matches > 0).then(|| {
            I18n::format(
                locale,
                "library",
                "analyzedCoverageTooltip",
                &[
                    ("analyzed", Param::from(total_analyzed)),
                    ("total", Param::from(total_matches)),
                ],
            )
        });

        let mut collections = div()
            .id("library-database-list")
            .role(gpui_kit::accesskit::Role::List)
            .v_flex()
            .gap(px(2.0))
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .child(
                gpui_kit::base::Button::new("library-db-all")
                    .tab_stop(true)
                    .selected(is_all)
                    .track_focus(&all_focus)
                    .accessibility_label(SharedString::from(format!(
                        "{all_label} ({total_matches})"
                    )))
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(transparent)
                    .focus_visible(move |s| s.border_2().border_color(p.accent))
                    .cursor_pointer()
                    .bg(if is_all { p.selected } else { p.surface_alt })
                    .text_color(if is_all { p.accent } else { p.text })
                    .hover(move |s| s.bg(p.selected))
                    .when_some(all_tip, |el, tip| {
                        el.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    })
                    .on_click(move |_, _, cx| {
                        ent_all.update(cx, |this, cx| {
                            this.active_saved_filter_id = None;
                            this.select_database(None, cx);
                        });
                    })
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .flex_1()
                            .min_w(px(0.0))
                            .child(action_icon(
                                ActionIconName::Deck,
                                14.0,
                                if is_all { p.accent } else { p.muted },
                            ))
                            .child(
                                div()
                                    .text_label()
                                    .font_weight(if is_all {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
                                    .truncate()
                                    .child(all_label),
                            ),
                    )
                    .child(
                        div()
                            .text_micro()
                            .tabular_nums()
                            .text_color(if is_all { p.accent } else { p.muted })
                            .child(all_count_label),
                    ),
            );

        // Smart collections (Saved Library Filters)
        if !self.saved_filters.is_empty() {
            collections = collections.child(section_heading(I18n::t(
                locale,
                "library",
                "smartCollections",
            )));
            for filter in self.saved_filters.iter() {
                let fid = filter.id;
                let fver = filter.version;
                let selected = self.active_saved_filter_id == Some(fid);
                let fname = filter.name.clone();
                let filter_clone = filter.clone();
                let ent_apply = entity.clone();
                let ent_delete = entity.clone();
                let delete_tip = I18n::t(locale, "library", "deleteSmartCollection");

                collections = collections.child(
                    div()
                        .id(SharedString::from(format!("library-smart-filter-{fid}")))
                        .test_support()
                        .h_flex()
                        .items_center()
                        .gap(px(4.0))
                        .rounded(px(6.0))
                        .bg(if selected { p.selected } else { p.surface_alt })
                        .hover(move |s| s.bg(p.selected))
                        .child(
                            gpui_kit::base::Button::new(SharedString::from(format!(
                                "library-smart-filter-btn-{fid}"
                            )))
                            .h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .flex_1()
                            .min_w(px(0.0))
                            .px(px(10.0))
                            .py(px(5.0))
                            .cursor_pointer()
                            .text_color(if selected { p.accent } else { p.text })
                            .on_click(move |_, window, cx| {
                                let saved = filter_clone.clone();
                                ent_apply.update(cx, |this, cx| {
                                    this.apply_saved_filter(&saved, window, cx);
                                });
                            })
                            .child(action_icon(
                                ActionIconName::Filter,
                                13.0,
                                if selected { p.accent } else { p.muted },
                            ))
                            .child(
                                div()
                                    .text_label()
                                    .font_weight(if selected {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
                                    .truncate()
                                    .child(fname),
                            ),
                        )
                        .child(
                            ActionButton::new(SharedString::from(format!(
                                "library-smart-filter-del-{fid}"
                            )))
                            .icon(ActionIconName::Close)
                            .tooltip(delete_tip)
                            .variant(ActionButtonVariant::Ghost)
                            .dense_nav()
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent_delete.update(cx, |this, cx| {
                                    this.delete_saved_filter(fid, fver, cx);
                                });
                            }),
                        ),
                );
            }
        }

        // User collections
        let user_dbs: Vec<_> = self.databases.iter().filter(|d| !d.is_system).collect();
        if !user_dbs.is_empty() {
            collections =
                collections.child(section_heading(I18n::t(locale, "library", "collections")));
            for db in user_dbs {
                collections = collections.child(render_db_row(db, window, cx));
            }
        }

        // System databases
        let system_dbs: Vec<_> = self.databases.iter().filter(|d| d.is_system).collect();
        if !system_dbs.is_empty() {
            collections = collections.child(section_heading(I18n::t(
                locale,
                "library",
                "systemDatabases",
            )));
            for db in system_dbs {
                collections = collections.child(render_db_row(db, window, cx));
            }
        }

        div()
            .id("library-database-sidebar")
            .test_support()
            .v_flex()
            .w(px(self.sidebar_width))
            .flex_shrink_0()
            .h_full()
            .min_h(px(0.0))
            .bg(p.surface_alt)
            .border_r_1()
            .border_color(p.border)
            .p(px(12.0))
            .gap(px(8.0))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(div().text_panel().text_color(p.text).child(I18n::t(
                        locale,
                        "library",
                        "databases",
                    )))
                    .child({
                        let ent = entity.clone();
                        ActionButton::new("library-new-database-btn")
                            .icon(ActionIconName::Add)
                            .tooltip(I18n::t(locale, "library", "newDatabase"))
                            .dense_nav()
                            .palette(p)
                            .disabled(self.facade.is_none())
                            .on_click(move |_, window, cx| {
                                ent.update(cx, |this, cx| {
                                    this.open_database_form_modal(None, window, cx);
                                });
                            })
                    }),
            )
            .child(collections)
    }
}
