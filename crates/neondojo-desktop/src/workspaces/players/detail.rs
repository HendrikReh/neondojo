//! Detail pane of the Players page: header, tabs and the Profile tab.

use super::*;

/// One data column of the match list: its width and its heading.
type MatchColumn = (table::ColumnWidth, &'static str);

fn pr_text(locale: Locale, value: Option<f64>) -> String {
    value
        .map(|v| profile_pr(locale, v))
        .unwrap_or_else(|| "—".to_string())
}

/// A card on the Profile tab, without its content.
fn card(p: NeonPalette, gap: f32) -> gpui_kit::Div {
    div()
        .v_flex()
        .gap(px(gap))
        .p(px(14.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .shadow(p.card_shadow())
}

impl PlayersWorkspace {
    pub(super) fn render_detail_pane(
        &self,
        p: NeonPalette,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let error_banner = self.error_message.clone().map(|msg| {
            StatusBanner::new("players-error-banner", BannerKind::Error, msg).palette(p)
        });
        let Some(details) = &self.details else {
            return self.render_empty_detail(error_banner, p, locale);
        };

        let sticky_header = self.render_detail_header(details, p, locale, window, cx);
        let banners = self.render_detail_banners(error_banner, p, locale, cx);
        let tab_body = match self.detail_tab {
            DetailTab::Profile => self.render_profile_tab(details, p, locale, window, cx),
            DetailTab::Stats => div()
                .id("players-detail-pane")
                .test_support()
                .v_flex()
                .flex_1()
                .min_h(px(0.0))
                .overflow_hidden()
                .p(px(16.0))
                .children(self.stats_view.as_ref().map(|(view, _)| view.clone()))
                .into_any_element(),
            DetailTab::Insights => div()
                .id("players-detail-pane")
                .test_support()
                .v_flex()
                .flex_1()
                .min_h(px(0.0))
                .overflow_hidden()
                .p(px(16.0))
                .children(self.insights_view.as_ref().map(|(view, _)| view.clone()))
                .into_any_element(),
        };

        div()
            .v_flex()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .min_h(px(0.0))
            .child(sticky_header)
            .when_some(banners, |this, el| this.child(el))
            .child(tab_body)
            .into_any_element()
    }

    fn render_empty_detail(
        &self,
        error_banner: Option<StatusBanner>,
        p: NeonPalette,
        locale: Locale,
    ) -> gpui_kit::AnyElement {
        let name = self.selection.and_then(|s| self.known_name_for(s));
        let msg = if self.details_loading {
            I18n::t(locale, "player-directory", "loading")
        } else {
            I18n::t(locale, "player-directory", "choose")
        };
        div()
            .flex_1()
            .h_full()
            .p(px(24.0))
            .text_body()
            .text_color(p.muted)
            .v_flex()
            .gap(px(8.))
            .when_some(name, |pane, name| {
                pane.child(div().text_panel().text_color(p.text).child(name))
            })
            .when(error_banner.is_none(), |this| this.child(msg))
            .children(error_banner)
            .into_any_element()
    }

    fn refresh_button(p: NeonPalette, locale: Locale, cx: &Context<Self>) -> ActionButton {
        let refresh_ent = cx.entity();
        ActionButton::new("players-action-refresh")
            .icon(ActionIconName::Refresh)
            .label(I18n::t(locale, "player-directory", "refresh"))
            .ghost()
            .palette(p)
            .on_click(move |_, _, cx| {
                refresh_ent.update(cx, |ws, cx| ws.mark_dirty_or_refresh(cx));
            })
    }

    fn pin_button(
        &self,
        profile_id: Uuid,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> ActionButton {
        let pinned = self.directory.favorites.contains(&profile_id);
        ActionButton::new("players-favorite")
            .icon(ActionIconName::Bookmark)
            .ghost()
            .dense_nav()
            .active(pinned)
            .tooltip(I18n::t(
                locale,
                "player-directory",
                if pinned { "unpinProfile" } else { "pinProfile" },
            ))
            .palette(p)
            .on_click(cx.listener(move |ws, _, _, cx| {
                if pinned {
                    ws.directory.favorites.retain(|id| *id != profile_id);
                } else {
                    ws.directory.favorites.push(profile_id);
                }
                ws.save_directory(cx);
            }))
    }

    fn real_player_actions(
        &self,
        d: &PlayerDetails,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> gpui_kit::AnyElement {
        let entity = cx.entity();
        let profile_id = d.profile.id;
        let ent_edit = entity.clone();
        let ent_merge = entity.clone();
        let can_add_to_vp = d.profile.virtual_profile.is_none() && !self.virtuals.is_empty();
        let pid = d.profile.id;
        let pname = d.profile.display_name.clone();
        let ent_add_vp = entity.clone();

        div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(self.export_button(p, locale, cx))
            .child(self.pin_button(profile_id, p, locale, cx))
            .child(Self::refresh_button(p, locale, cx))
            .when(can_add_to_vp, |row| {
                row.child(
                    ActionButton::new("player-action-add-to-virtual")
                        .icon(ActionIconName::Add)
                        .label(I18n::t(locale, "player-directory", "addToVirtual"))
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            open_add_to_virtual_profile_dialog(
                                pid,
                                pname.clone(),
                                ent_add_vp.read(cx).virtuals.clone(),
                                ent_add_vp.clone(),
                                window,
                                cx,
                            );
                        }),
                )
            })
            .child(
                ActionButton::new("player-action-edit")
                    .icon(ActionIconName::Edit)
                    .label(I18n::t(locale, "player-directory", "editShort"))
                    .palette(p)
                    .on_click(move |_, window, cx| {
                        let Some(SelectedDetails::Real(edit_det)) =
                            ent_edit.read(cx).details.clone()
                        else {
                            return;
                        };
                        if edit_det.profile.id != profile_id {
                            return;
                        }
                        open_edit_player_dialog(edit_det, ent_edit.clone(), window, cx);
                    }),
            )
            .child(
                ActionButton::new("player-action-merge")
                    .icon(ActionIconName::Merge)
                    .label(I18n::t(locale, "player-directory", "mergeShort"))
                    .palette(p)
                    .on_click(move |_, window, cx| {
                        let Some(SelectedDetails::Real(merge_det)) =
                            ent_merge.read(cx).details.clone()
                        else {
                            return;
                        };
                        if merge_det.profile.id != profile_id {
                            return;
                        }
                        open_merge_player_dialog(merge_det, ent_merge.clone(), window, cx);
                    }),
            )
            .into_any_element()
    }

    fn virtual_profile_actions(
        &self,
        v: &VirtualPlayerDetails,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> gpui_kit::AnyElement {
        let entity = cx.entity();
        let profile_id = v.profile.id;
        let vp_id = v.profile.id;
        let show_set_me = !v.profile.is_me;
        let ent_me = entity.clone();
        let ent_add = entity.clone();
        let ent_ren = entity.clone();
        let ent_del = entity.clone();
        div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(self.export_button(p, locale, cx))
            .child(self.pin_button(profile_id, p, locale, cx))
            .child(Self::refresh_button(p, locale, cx))
            .when(show_set_me, |row| {
                row.child(
                    ActionButton::new("vp-action-set-my-profile")
                        .icon(ActionIconName::Confirm)
                        .label(I18n::t(locale, "player-directory", "setMyProfile"))
                        .disabled(self.setting_my_profile)
                        .palette(p)
                        .on_click(move |_, _, cx| {
                            ent_me.update(cx, |ws, cx| ws.set_my_player_profile(vp_id, cx));
                        }),
                )
            })
            .child(
                ActionButton::new("vp-action-add-member")
                    .icon(ActionIconName::Add)
                    .label(I18n::t(locale, "virtual-player", "addMember"))
                    .palette(p)
                    .on_click(move |_, window, cx| {
                        let Some(SelectedDetails::Virtual(add_det)) =
                            ent_add.read(cx).details.clone()
                        else {
                            return;
                        };
                        if add_det.profile.id != profile_id {
                            return;
                        }
                        open_add_virtual_member_dialog(add_det, ent_add.clone(), window, cx);
                    }),
            )
            .child(
                ActionButton::new("vp-action-rename")
                    .icon(ActionIconName::Edit)
                    .label(I18n::t(locale, "virtual-player", "rename"))
                    .palette(p)
                    .on_click(move |_, window, cx| {
                        let Some(SelectedDetails::Virtual(ren_det)) =
                            ent_ren.read(cx).details.clone()
                        else {
                            return;
                        };
                        if ren_det.profile.id != profile_id {
                            return;
                        }
                        open_rename_virtual_profile_dialog(&ren_det, ent_ren.clone(), window, cx);
                    }),
            )
            .child(
                ActionButton::new("vp-action-delete")
                    .icon(ActionIconName::Delete)
                    .label(I18n::t(locale, "virtual-player", "delete"))
                    .danger()
                    .palette(p)
                    .on_click(move |_, window, cx| {
                        let Some(SelectedDetails::Virtual(del_det)) =
                            ent_del.read(cx).details.clone()
                        else {
                            return;
                        };
                        if del_det.profile.id != profile_id {
                            return;
                        }
                        open_delete_virtual_profile_dialog(&del_det, ent_del.clone(), window, cx);
                    }),
            )
            .into_any_element()
    }

    /// The tab bar (Profile | Stats | Insights).
    fn render_detail_tabs(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let tab_items: Vec<TextNavItem> = DetailTab::ALL
            .iter()
            .map(|tab| {
                TextNavItem::new(tab.id(), tab.label(locale))
                    .element_id(format!("player-detail-tab-{}", tab.id()))
            })
            .collect();
        let tab_ent = cx.entity();
        div()
            .id("player-detail-tabs-container")
            .test_support()
            .key_context(CTX_TEXT_NAV)
            .on_action(cx.listener(|ws, _: &NavPrev, _, cx| {
                ws.step_detail_tab(RovingStep::Prev, cx);
            }))
            .on_action(cx.listener(|ws, _: &NavNext, _, cx| {
                ws.step_detail_tab(RovingStep::Next, cx);
            }))
            .on_action(cx.listener(|ws, _: &NavFirst, _, cx| {
                ws.step_detail_tab(RovingStep::First, cx);
            }))
            .on_action(cx.listener(|ws, _: &NavLast, _, cx| {
                ws.step_detail_tab(RovingStep::Last, cx);
            }))
            .child(
                TextNavBar::new("player-detail-tabs", tab_items)
                    .active(Some(self.detail_tab.id()))
                    .density(TextNavDensity::Inline)
                    .palette(p)
                    .on_select(move |id, _, cx| {
                        if let Some(tab) = DetailTab::ALL.into_iter().find(|tab| tab.id() == id) {
                            tab_ent.update(cx, |ws, cx| ws.set_detail_tab(tab, cx));
                        }
                    }),
            )
    }

    /// Back and forward, the name of the profile, its kind and its counts.
    fn render_detail_title(
        &self,
        details: &SelectedDetails,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (profile_id, title, match_count, game_count, is_virtual, is_me) = match details {
            SelectedDetails::Real(d) => (
                d.profile.id,
                d.profile.display_name.clone(),
                d.profile.match_count,
                d.profile.game_count,
                false,
                false,
            ),
            SelectedDetails::Virtual(v) => (
                v.profile.id,
                v.profile.name.clone(),
                v.profile.match_count,
                v.profile.game_count,
                true,
                v.profile.is_me,
            ),
        };
        let back_ent = cx.entity();
        let fwd_ent = cx.entity();
        div()
            .h_flex()
            .items_center()
            .gap(px(8.0))
            .flex_wrap()
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(
                        ActionButton::new("players-nav-back")
                            .icon(ActionIconName::Back)
                            .tooltip(I18n::t(locale, "player-directory", "back"))
                            .disabled(!self.can_go_back())
                            .ghost()
                            .dense_nav()
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                back_ent.update(cx, |ws, cx| {
                                    ws.navigate_back(window, cx);
                                });
                            }),
                    )
                    .child(
                        ActionButton::new("players-nav-forward")
                            .icon(ActionIconName::Next)
                            .tooltip(I18n::t(locale, "player-directory", "forward"))
                            .disabled(!self.can_go_forward())
                            .ghost()
                            .dense_nav()
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                fwd_ent.update(cx, |ws, cx| {
                                    ws.navigate_forward(window, cx);
                                });
                            }),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!(
                        "player-profile-title-{profile_id}"
                    )))
                    .test_support()
                    .text_page()
                    .text_color(p.text)
                    .child(title),
            )
            .child(
                div()
                    .text_meta()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(p.surface_alt)
                    .text_color(p.muted)
                    .child(if is_virtual {
                        I18n::t(locale, "virtual-player", "kind")
                    } else {
                        I18n::t(locale, "player-directory", "profile")
                    }),
            )
            .when(is_me, |this| {
                this.child(
                    div()
                        .id("player-my-profile-badge")
                        .test_support()
                        .text_meta()
                        .font_weight(FontWeight::SEMIBOLD)
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .bg(p.accent)
                        .text_color(p.accent_text)
                        .child(I18n::t(locale, "player-directory", "myProfileBadge")),
                )
            })
            .child(
                div()
                    .text_meta()
                    .tabular_nums()
                    .text_color(p.muted)
                    .child(I18n::format(
                        locale,
                        "player-directory",
                        "counts",
                        &[
                            ("matches", Param::from(match_count)),
                            ("games", Param::from(game_count)),
                        ],
                    )),
            )
    }

    /// Stays in place while the tab below it scrolls.
    fn render_detail_header(
        &self,
        details: &SelectedDetails,
        p: NeonPalette,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ratings = details.ratings();
        let header_actions = match details {
            SelectedDetails::Real(d) => self.real_player_actions(d, p, locale, cx),
            SelectedDetails::Virtual(v) => self.virtual_profile_actions(v, p, locale, cx),
        };
        let tab_bar = self.render_detail_tabs(p, locale, cx);
        div()
            .id("players-sticky-header")
            .test_support()
            .v_flex()
            .flex_none()
            .gap(px(6.0))
            .px(px(20.0))
            .pt(px(12.0))
            .pb(px(0.0))
            .border_b_1()
            .border_color(p.border)
            .bg(p.surface)
            // Row 1: Back/Forward + Title + Badges + Counts + Right-aligned Actions
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .flex_wrap()
                    .child(self.render_detail_title(details, p, locale, cx))
                    .child(header_actions),
            )
            // Row 2: TextNavBar
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(tab_bar)
                    .when(
                        self.detail_tab != DetailTab::Profile
                            && (!ratings.is_empty()
                                || self.insight_filter.rating_profile.is_some()),
                        |row| row.child(self.analysis_picker(ratings, locale, window, cx)),
                    ),
            )
    }

    /// Notices shown between the header and the tab.
    fn render_detail_banners(
        &self,
        error_banner: Option<StatusBanner>,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let reload_ent = cx.entity();
        let has_banners = self.status_notice.is_some()
            || self.conflict_message.is_some()
            || error_banner.is_some();
        has_banners.then(|| {
            div()
                .v_flex()
                .flex_none()
                .gap(px(6.0))
                .px(px(20.0))
                .pt(px(10.0))
                .when_some(self.status_notice.clone(), |this, msg| {
                    this.child(
                        StatusBanner::new("players-status-notice", BannerKind::Success, msg)
                            .palette(p),
                    )
                })
                .when_some(self.conflict_message.clone(), |this, msg| {
                    this.child(
                        StatusBanner::new("players-conflict-banner", BannerKind::Warning, msg)
                            .palette(p)
                            .on_retry(
                                I18n::t(locale, "player-directory", "reload"),
                                move |_, _, cx| {
                                    reload_ent.update(cx, |ws, cx| {
                                        ws.conflict_message = None;
                                        ws.load_selected_details(cx);
                                        ws.load_virtuals_and_databases(cx);
                                    });
                                },
                            ),
                    )
                })
                .children(error_banner)
        })
    }

    fn render_profile_tab(
        &self,
        details: &SelectedDetails,
        p: NeonPalette,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        div()
            .id("players-detail-pane")
            .test_support()
            .track_scroll(&self.detail_scroll)
            .v_flex()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .gap(px(14.0))
            .p(px(20.0))
            .child(self.render_identity_card(details, p, locale, cx))
            .child(self.render_rating_card(details, p, locale, cx))
            .child(self.render_match_card(p, locale, window, cx))
            .into_any_element()
    }

    /// Who the profile is: aliases and personal data, or the included players.
    fn render_identity_card(
        &self,
        details: &SelectedDetails,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (metadata, identity) = match details {
            SelectedDetails::Real(d) => (
                render_profile_metadata(d, locale, p),
                Self::render_aliases(d, p, locale, cx),
            ),
            SelectedDetails::Virtual(v) => (None, self.render_members(v, p, locale, cx)),
        };
        card(p, 10.0)
            .id("player-profile-identity-card")
            .test_support()
            .when_some(metadata, |card, metadata| card.child(metadata))
            .child(identity)
    }

    fn render_aliases(
        d: &PlayerDetails,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> gpui_kit::AnyElement {
        let aliases_title = I18n::t(locale, "player-directory", "aliases");
        let aliases = div()
            .id("player-profile-aliases")
            .test_support()
            .role(gpui_kit::Role::Group)
            .aria_label(aliases_title)
            .v_flex()
            .gap(px(6.0))
            .child(
                div()
                    .text_label()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.muted)
                    .child(aliases_title),
            )
            .child(alias_chips(&d.aliases, locale, p));
        let mut section = div().v_flex().gap(px(8.0)).child(aliases);
        if let Some(vp) = &d.profile.virtual_profile {
            let vp_id = vp.id;
            let ent = cx.entity();
            section = section.child(
                div().h_flex().child(
                    gpui_kit::base::Button::new("player-part-of-vp")
                        .h_flex()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(p.accent)
                        .bg(p.selected)
                        .cursor_pointer()
                        .text_meta()
                        .text_color(p.accent)
                        .on_click(move |_, _, cx| {
                            ent.update(cx, |ws, cx| {
                                ws.select_entry(PlayerSelection::Virtual(vp_id), cx);
                            });
                        })
                        .child(format!(
                            "{}: {}",
                            I18n::t(locale, "virtual-player", "partOf"),
                            vp.name
                        )),
                ),
            );
        }
        section.into_any_element()
    }

    fn render_members(
        &self,
        v: &VirtualPlayerDetails,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> gpui_kit::AnyElement {
        let members_title = I18n::t(locale, "virtual-player", "includedProfiles");
        let mut section = div()
            .id("virtual-profile-members")
            .test_support()
            .role(gpui_kit::Role::Group)
            .aria_label(members_title)
            .v_flex()
            .gap(px(6.0))
            .child(
                div()
                    .text_label()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.muted)
                    .child(members_title),
            );
        if v.members.is_empty() {
            section = section.child(div().text_meta().text_color(p.muted).child(I18n::t(
                locale,
                "virtual-player",
                "noMembers",
            )));
        } else {
            for member in &v.members {
                section = section.child(self.render_member(v, member, p, locale, cx));
            }
        }
        section.into_any_element()
    }

    fn render_member(
        &self,
        v: &VirtualPlayerDetails,
        member: &neondojo::player_directory::VirtualPlayerMember,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let vp_id = v.profile.id;
        let vp_ver = v.profile.version;
        let mid = member.id;
        let ent_open = cx.entity();
        let ent_rem = cx.entity();
        // Properly interpolate `{name}` and `{group}` in removeMember tooltip!
        let remove_tip = I18n::format(
            locale,
            "virtual-player",
            "removeMember",
            &[
                ("name", Param::from(member.display_name.clone())),
                ("group", Param::from(v.profile.name.clone())),
            ],
        );
        div()
            .id(SharedString::from(format!("vp-member-chip-{mid}")))
            .test_support()
            .role(gpui_kit::Role::Group)
            .aria_label(member.display_name.clone())
            .v_flex()
            .gap(px(6.0))
            .px(px(8.0))
            .py(px(6.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(p.border)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        gpui_kit::base::Button::new(SharedString::from(format!(
                            "vp-member-open-{mid}"
                        )))
                        .cursor_pointer()
                        .text_meta()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.accent)
                        .on_click(move |_, _, cx| {
                            ent_open.update(cx, |ws, cx| {
                                ws.select_entry(PlayerSelection::Real(mid), cx);
                            });
                        })
                        .child(format!(
                            "{} ({})",
                            member.display_name,
                            format_int(locale, member.match_count)
                        )),
                    )
                    .child(
                        ActionButton::new(SharedString::from(format!("vp-member-remove-{mid}")))
                            .icon(ActionIconName::Close)
                            .tooltip(remove_tip)
                            .ghost()
                            .dense_nav()
                            .disabled(self.removing_member.is_some())
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent_rem.update(cx, |ws, cx| {
                                    ws.remove_virtual_member(vp_id, mid, vp_ver, cx);
                                });
                            }),
                    ),
            )
            .child(alias_chips(&member.aliases, locale, p))
    }

    /// The profile's ratings and the button that analyses its unrated matches.
    fn render_rating_card(
        &self,
        details: &SelectedDetails,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let ratings = details.ratings();
        let rateable_count = match details {
            SelectedDetails::Real(d) => d.rateable_match_count,
            SelectedDetails::Virtual(v) => v.profile.rateable_match_count,
        };
        // The count and modal share exactly the same eligible IDs.
        let unrated_remaining = self
            .profile_targets
            .as_ref()
            .map_or(0, |ids| ids.len() as i64);
        let analyze_ent = cx.entity();
        card(p, 10.0)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .flex_wrap()
                    .child(div().text_panel().text_color(p.text).child(I18n::t(
                        locale,
                        "player-directory",
                        "pr",
                    )))
                    .when(!ratings.is_empty(), |row| {
                        row.child(div().text_meta().text_color(p.muted).child(I18n::format(
                            locale,
                            "player-directory",
                            "coverage",
                            &[
                                ("rated", Param::from(self.rated_matches as i64)),
                                ("total", Param::from(rateable_count)),
                            ],
                        )))
                    })
                    .child(self.xg_control(locale, p, cx))
                    .when(unrated_remaining > 0, |this| {
                        this.child(
                            ActionButton::new("player-analyze-unrated-btn")
                                .icon(ActionIconName::Analysis)
                                .label(I18n::format(
                                    locale,
                                    "player-directory",
                                    "analyzeProfile",
                                    &[("count", Param::from(unrated_remaining))],
                                ))
                                .tooltip(I18n::t(locale, "player-directory", "analyzeProfileHint"))
                                .disabled(self.analyzing_unrated)
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    analyze_ent.update(cx, |ws, cx| ws.start_analyze_unrated(cx));
                                }),
                        )
                    }),
            )
            .when(Self::xg_folder(cx).is_some(), |section| {
                section.child(
                    div()
                        .text_meta()
                        .text_color(p.muted)
                        .child(self.xg_status(locale)),
                )
            })
            .when(ratings.is_empty(), |section| {
                section
                    .child(div().text_body().text_color(p.muted).child(I18n::t(
                        locale,
                        "player-directory",
                        "noPr",
                    )))
                    .child(div().text_meta().text_color(p.muted).child(I18n::format(
                        locale,
                        "player-directory",
                        "coverage",
                        &[
                            ("rated", Param::from(0_i64)),
                            ("total", Param::from(rateable_count)),
                        ],
                    )))
            })
            .when(!ratings.is_empty(), |card| {
                card.child(self.rating_table(ratings, rateable_count, locale, p, cx))
            })
    }

    /// The profile's matches, filtered by database and split into pages.
    fn render_match_card(
        &self,
        p: NeonPalette,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let columns = self.match_columns(locale, cx);
        let mut match_table = table::sized(
            "player-matches-table",
            p,
            columns.iter().map(|(width, _)| *width),
            6.,
        )
        .accessibility_label(I18n::t(locale, "player-directory", "matches"))
        .column_count(columns.len())
        .row_count(self.matches.len() + 1)
        .child(Self::render_match_table_header(&columns, p, cx));
        for (idx, m) in self.matches.iter().enumerate() {
            match_table = match_table.child(self.render_match_row(idx, m, &columns, p, locale, cx));
        }
        let empty_text = self.matches.is_empty().then(|| {
            I18n::t(
                locale,
                "player-directory",
                if self.matches_loading {
                    "loading"
                } else {
                    "noMatches"
                },
            )
        });
        card(p, 4.0)
            .child(self.render_match_card_header(p, locale, window, cx))
            .child(table::scroll("player-matches-scroll", match_table))
            .when_some(empty_text, |card, text| {
                card.child(
                    div()
                        .p(px(12.0))
                        .text_body()
                        .text_color(p.muted)
                        .child(text),
                )
            })
            .child(self.render_match_card_footer(p, cx))
    }

    fn render_match_card_header(
        &self,
        p: NeonPalette,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let db_bar = database_scope_choices(
            "player-matches-database",
            &self.databases,
            self.selected_database_id,
            |ws, database, cx| {
                ws.selected_database_id = database;
                ws.matches_page = 1;
                ws.load_selected_matches(cx);
                cx.notify();
            },
            window,
            cx,
        );
        div()
            .h_flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .flex_wrap()
            .child(div().text_panel().text_color(p.text).child(I18n::t(
                locale,
                "player-directory",
                "matches",
            )))
            .child(
                ActionButton::new("player-more-columns")
                    .icon(ActionIconName::Settings)
                    .ghost()
                    .active(self.directory.match_details)
                    .label(I18n::t(locale, "player-directory", "detailedHistory"))
                    .palette(p)
                    .on_click(cx.listener(|ws, _, _, cx| {
                        ws.directory.match_details = !ws.directory.match_details;
                        ws.save_directory(cx);
                    })),
            )
            .child(db_bar)
    }

    fn match_columns(&self, locale: Locale, cx: &App) -> Vec<MatchColumn> {
        let layout = table::Layout::new(MATCHES_TABLE_ID, cx);
        let expanded = self.directory.match_details;
        let mut columns = vec![
            (Fixed(96.), I18n::t(locale, "player-directory", "date")),
            (Fill(80.), I18n::t(locale, "position-browser", "opponent")),
            (
                Fixed(110.),
                I18n::t(locale, "player-directory", "matchFormat"),
            ),
            (Fixed(80.), I18n::t(locale, "library", "result")),
            (Fixed(64.), I18n::t(locale, "player-directory", "prColumn")),
        ];
        if expanded {
            columns.extend([
                (Fixed(75.), I18n::t(locale, "player-directory", "oppPr")),
                (Fixed(65.), I18n::t(locale, "player-directory", "prDiff")),
                (
                    Fixed(150.),
                    I18n::t(locale, "player-directory", "eventName"),
                ),
                (
                    Fixed(175.),
                    I18n::t(locale, "player-directory", "sourceProfile"),
                ),
            ]);
        }
        columns.push((Fixed(90.), I18n::t(locale, "library", "actions")));
        let column_count = columns.len();
        for (i, (width, _)) in columns.iter_mut().enumerate() {
            *width = layout.width(match_column_key(i, column_count), *width);
        }
        columns
    }

    fn render_match_table_header(
        columns: &[MatchColumn],
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> gpui_kit::base::TableRow {
        let layout = table::Layout::new(MATCHES_TABLE_ID, cx);
        let column_count = columns.len();
        let entity = cx.entity();
        table::header("player-matches-header", p).children(columns.iter().enumerate().map(
            |(index, (width, label))| {
                let key = match_column_key(index, column_count);
                let mut head = table::head(index + 1);
                if matches!(key, 3..=7) {
                    head = head.h_flex().justify_end();
                }
                let head = if index < 5 {
                    let order = layout.sort().unwrap_or((0, true));
                    let descending = (order.0 == index).then_some(order.1);
                    let owner = entity.clone();
                    head.child(table::sort_button(
                        index,
                        label,
                        descending,
                        p,
                        move |_, cx| {
                            table::update_preferences("player-matches-table", cx, |prefs| {
                                prefs.sort = Some(crate::local_state::TableSort::new(
                                    index.to_string(),
                                    descending == Some(false),
                                ));
                            });
                            owner.update(cx, |workspace, cx| {
                                workspace.matches_page = 1;
                                workspace.load_selected_matches(cx);
                            });
                        },
                    ))
                } else {
                    head.child(*label)
                };
                width.apply(layout.resize_head(head, key, p))
            },
        ))
    }

    fn render_match_row(
        &self,
        idx: usize,
        m: &DatabaseMatch,
        columns: &[MatchColumn],
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> gpui_kit::base::TableRow {
        let entity = cx.entity();
        let expanded = self.directory.match_details;
        let cell = table::cells(columns);
        let view = resolve_match_perspective(m);
        let mid = m.id;
        let ent_open = entity.clone();
        let ent_row_dbl = entity.clone();
        let ent_row_key = entity.clone();
        let ent_opp = entity.clone();
        let opp_id = view.opponent_id;
        let opp_name = view.opponent_name.clone();

        let date_text = m
            .played_on
            .map(|d| crate::i18n::format_match_date_medium(locale, d))
            .unwrap_or_else(|| "—".to_string());
        let format_text = I18n::match_length(locale, m.match_length);
        let score_text = match (view.player_score, view.opponent_score) {
            (Some(ps), Some(os)) => format!("{ps}–{os}"),
            _ => "—".to_string(),
        };
        let score_color = match view.outcome {
            PlayerMatchOutcome::Win => p.success_text,
            PlayerMatchOutcome::Loss => p.danger_text,
            _ => p.text,
        };
        let delta = export::difference(m, &view);
        let opp_cell = if !view.both_sides {
            gpui_kit::base::Button::new(SharedString::from(format!("match-opp-{mid}")))
                .justify_start()
                .w_full()
                .cursor_pointer()
                .text_color(p.accent)
                .font_weight(FontWeight::MEDIUM)
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    let name = opp_name.clone();
                    ent_opp.update(cx, |ws, cx| {
                        ws.select_opponent(opp_id, name, window, cx);
                    });
                })
                .child(view.opponent_name)
                .into_any_element()
        } else {
            div()
                .w_full()
                .text_color(p.muted)
                .child(I18n::t(locale, "player-directory", "bothSides"))
                .into_any_element()
        };

        let row = table::activatable(
            table::row(
                SharedString::from(format!("player-match-row-{mid}")),
                idx + 2,
                p,
            ),
            p,
        )
        .cursor_pointer()
        .hover(move |s| s.bg(p.surface_alt))
        .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, _, cx| {
            if ev.click_count >= 2 {
                ent_row_dbl.update(cx, |ws, cx| ws.open_match(mid, cx));
            }
        })
        .on_key_down(move |ev: &KeyDownEvent, _, cx| {
            if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                ent_row_key.update(cx, |ws, cx| ws.open_match(mid, cx));
                cx.stop_propagation();
            }
        });

        row.child(cell(1).tabular_nums().text_color(p.muted).child(date_text))
            .child(cell(2).child(opp_cell))
            .child(cell(3).text_color(p.text).child(format_text))
            .child(
                cell(4)
                    .text_right()
                    .tabular_nums()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(score_color)
                    .child(score_text),
            )
            .child(
                cell(5)
                    .text_right()
                    .tabular_nums()
                    .text_color(p.text)
                    .child(pr_text(locale, view.player_pr)),
            )
            .when(expanded, |row| {
                row.child(
                    cell(6)
                        .text_right()
                        .tabular_nums()
                        .child(pr_text(locale, view.opponent_pr)),
                )
                .child(
                    cell(7).text_right().tabular_nums().child(
                        delta
                            .map(|d| {
                                format!(
                                    "{}{}",
                                    if d > 0. { "+" } else { "" },
                                    format_decimal(locale, d, 2, 2)
                                )
                            })
                            .unwrap_or_else(|| "—".into()),
                    ),
                )
                .child(
                    cell(8)
                        .truncate()
                        .child(m.tournament.clone().unwrap_or_else(|| "—".into())),
                )
                .child(cell(9).truncate().child(export::source(m, locale)))
            })
            .child(
                cell(columns.len()).h_flex().justify_end().child(
                    ActionButton::new(SharedString::from(format!("player-open-match-{mid}")))
                        .icon(ActionIconName::Analysis)
                        .label(I18n::t(locale, "player-directory", "openMatch"))
                        .ghost()
                        .palette(p)
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            ent_open.update(cx, |ws, cx| ws.open_match(mid, cx));
                        }),
                ),
            )
    }

    fn render_match_card_footer(
        &self,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let matches_last_page = self.last_matches_page();
        let page_ent = cx.entity();
        div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .pt(px(8.0))
            .child(rows_per_page(
                "player-matches-page-size",
                self.matches_page_size,
                p,
                cx,
                cx.listener(|ws, &size, _, cx| {
                    ws.matches_page_size = size;
                    ws.matches_page = 1;
                    save_page_size(MATCHES_TABLE_ID, size, cx);
                    ws.load_selected_matches(cx);
                    cx.notify();
                }),
            ))
            .when(matches_last_page > 1, |footer| {
                footer.child(
                    NumberedSearchPagination::new(
                        "player-matches-pagination",
                        self.matches_page,
                        matches_last_page,
                    )
                    .disabled(self.matches_loading)
                    .palette(p)
                    .on_select(move |page, _, cx| {
                        page_ent.update(cx, |ws, cx| {
                            ws.matches_page = page;
                            ws.load_selected_matches(cx);
                        });
                    }),
                )
            })
    }
}

fn render_profile_metadata(
    details: &PlayerDetails,
    locale: Locale,
    palette: NeonPalette,
) -> Option<gpui_kit::Div> {
    let country = details
        .profile
        .country_code
        .as_deref()
        .and_then(country_for_code);
    let year = details.birth_year;
    let pr = details.profile_pr;
    if country.is_none()
        && year.is_none()
        && pr.is_none()
        && details.comment.trim().is_empty()
        && details.tags.is_empty()
    {
        return None;
    }

    let label = |key| I18n::t(locale, "player-directory", key);
    let fact = |key, value: String| {
        div()
            .h_flex()
            .gap(px(4.0))
            .items_baseline()
            .child(
                div()
                    .text_meta()
                    .text_color(palette.muted)
                    .child(label(key)),
            )
            .child(div().text_label().text_color(palette.text).child(value))
    };
    Some(
        div()
            .v_flex()
            .gap(px(8.0))
            .when(
                country.is_some() || year.is_some() || pr.is_some(),
                |block| {
                    block.child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .gap(px(14.0))
                            .when_some(country, |row, country| {
                                row.child(fact(
                                    "country",
                                    format!(
                                        "{} {} ({})",
                                        country.flag(),
                                        country_name(locale, country),
                                        country.alpha3
                                    ),
                                ))
                            })
                            .when_some(year, |row, year| {
                                row.child(fact("birthYear", year.to_string()))
                            })
                            .when_some(pr, |row, pr| {
                                row.child(fact("manualRating", profile_pr(locale, pr)))
                            }),
                    )
                },
            )
            .when(!details.comment.trim().is_empty(), |block| {
                block.child(
                    div()
                        .v_flex()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_meta()
                                .text_color(palette.muted)
                                .child(label("comment")),
                        )
                        .child(
                            div()
                                .text_body()
                                .text_color(palette.text)
                                .whitespace_normal()
                                .child(details.comment.clone()),
                        ),
                )
            })
            .when(!details.tags.is_empty(), |block| {
                block.child(
                    div()
                        .h_flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_meta()
                                .text_color(palette.muted)
                                .child(label("tags")),
                        )
                        .children(details.tags.iter().map(|tag| tag_badge(tag, None, palette))),
                )
            }),
    )
}

impl EventEmitter<WorkspaceEvent> for PlayersWorkspace {}

impl Focusable for PlayersWorkspace {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
