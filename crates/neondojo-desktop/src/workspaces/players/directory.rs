//! Directory shortcuts, keyboard navigation and per-visit context.
use super::*;
use crate::ui::searchable_select::searchable_select;
use neondojo::player_directory::{MergeProfile, PlayerMergePreview};
use neondojo::player_insights::{InsightFocus, InsightPlayer};
use std::time::Duration;

#[derive(Clone)]
pub(super) struct Visit {
    comparison: ComparisonFilter,
    pub selection: PlayerSelection,
    tab: DetailTab,
    filter: StatsFilter,
    database: Option<Uuid>,
    first_match: usize,
    offset: gpui_kit::Point<gpui_kit::Pixels>,
    focus: InsightFocus,
}

pub(super) fn alias_description(
    alias: &neondojo::player_directory::PlayerAlias,
    locale: Locale,
) -> String {
    format!(
        "{} · {} ({})",
        I18n::t(locale, "player-directory", "matchedAlias"),
        alias.name,
        alias_platform_label(locale, &alias.platform)
    )
}

pub(super) fn hit_context(hit: &PlayerSearchHit, locale: Locale) -> Option<String> {
    hit.matching_alias
        .as_ref()
        .map(|alias| alias_description(alias, locale))
        .or_else(|| {
            (!hit.name_platforms.is_empty()).then(|| platforms(&hit.name_platforms, locale))
        })
}

pub(super) fn platforms(names: &[String], locale: Locale) -> String {
    names
        .iter()
        .map(|name| alias_platform_label(locale, name))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn fields(profile: &MergeProfile, locale: Locale) -> [String; 6] {
    [
        profile.profile.display_name.clone(),
        profile.profile.country_code.clone().unwrap_or_default(),
        profile
            .birth_year
            .map(|year| year.to_string())
            .unwrap_or_default(),
        // The preview also compares these values to flag discarded data.
        super::dialogs::pr_input_text(locale, profile.profile_pr),
        profile
            .profile
            .virtual_profile
            .as_ref()
            .map(|v| v.name.clone())
            .unwrap_or_default(),
        profile.comment.clone(),
    ]
}

pub(super) fn render_merge_preview(
    preview: &PlayerMergePreview,
    locale: Locale,
    p: NeonPalette,
) -> impl IntoElement + use<> {
    let t = |key| I18n::t(locale, "player-directory", key);
    let cell = |text: String, color| {
        div()
            .flex_1()
            .min_w_0()
            .text_color(color)
            .child(if text.is_empty() {
                "—".to_string()
            } else {
                text
            })
    };
    let row = || div().h_flex().items_start().gap(px(8.)).py(px(2.));
    let label = |key| {
        div()
            .w(px(100.))
            .flex_none()
            .text_color(p.muted)
            .child(t(key))
    };
    let mut table = div()
        .id("merge-changes")
        .max_h(px(210.))
        .overflow_y_scroll()
        .v_flex()
        .text_meta()
        .child(
            row()
                .child(label("profile"))
                .child(cell(t("mergeTarget").into(), p.text))
                .child(cell(t("mergeSource").into(), p.text))
                .child(cell(t("mergeAfter").into(), p.accent)),
        );
    let mut conflicts = false;
    for ((key, left), right) in [
        "mergeIdentity",
        "country",
        "birthYear",
        "manualRating",
        "mergeMember",
        "comment",
    ]
    .into_iter()
    .zip(fields(&preview.target, locale))
    .zip(fields(&preview.source, locale))
    {
        if left.is_empty() && right.is_empty() {
            continue;
        }
        let keep = if left.is_empty() && key != "mergeIdentity" {
            right.clone()
        } else {
            left.clone()
        };
        let lost = !right.is_empty() && keep != right;
        conflicts |= lost;
        table = table.child(
            row()
                .child(label(key))
                .child(cell(left, p.text))
                .child(cell(right, if lost { p.danger_text } else { p.text }))
                .child(cell(keep, p.accent)),
        );
    }
    let aliases = |profile: &MergeProfile| {
        profile
            .aliases
            .iter()
            .map(|alias| {
                format!(
                    "{} ({})",
                    alias.name,
                    alias_platform_label(locale, &alias.platform)
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    table
        .child(
            row()
                .child(label("aliases"))
                .child(cell(aliases(&preview.target), p.text))
                .child(cell(aliases(&preview.source), p.text)),
        )
        .when(!preview.combined_tags.is_empty(), |table| {
            table.child(
                row()
                    .child(label("tags"))
                    .child(cell(preview.combined_tags.join(", "), p.text)),
            )
        })
        .child(div().text_label().child(I18n::format(
            locale,
            "player-directory",
            "mergeDistinct",
            &[("count", Param::from(preview.distinct_matches))],
        )))
        .when(conflicts, |table| {
            table.child(div().text_color(p.danger_text).child(t("mergeDiscards")))
        })
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct AnalysisChoice {
    key: Option<Uuid>,
    label: SharedString,
}
impl gpui_kit::component::searchable_list::SearchableListItem for AnalysisChoice {
    type Value = Option<Uuid>;
    fn title(&self) -> SharedString {
        self.label.clone()
    }
    fn value(&self) -> &Self::Value {
        &self.key
    }
}

impl PlayersWorkspace {
    pub(super) fn analysis_picker(
        &self,
        ratings: &[neondojo::player_directory::PlayerRating],
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let t = |key| I18n::t(locale, "player-directory", key);
        let mut choices = vec![AnalysisChoice {
            key: None,
            label: t("allAnalyses").into(),
        }];
        choices.extend(ratings.iter().map(|r| AnalysisChoice {
            key: Some(neondojo::player_insights::rating_profile_id(&r.profile)),
            label: r.profile.clone().into(),
        }));
        let active = self.insight_filter.rating_profile;
        if !choices.iter().any(|choice| choice.key == active) {
            choices.push(AnalysisChoice {
                key: active,
                label: t("missingAnalysis").into(),
            });
        }
        let picker = searchable_select(
            "player-analysis-profile",
            choices,
            Some(active),
            |ws: &mut Self, key, _, cx| {
                if ws.insight_filter.rating_profile != key {
                    let next = StatsFilter {
                        rating_profile: key,
                        ..ws.insight_filter
                    };
                    ws.on_detail_event(&PlayerDetailEvent::FilterChanged(next), cx);
                    cx.notify();
                }
            },
            window,
            cx,
        )
        .accessibility_label(t("analysisProfile"))
        .search_placeholder(t("analysisProfile"));
        div()
            .w(px(315.))
            .max_w_full()
            .child(picker)
            .into_any_element()
    }

    fn visit(&self, selection: PlayerSelection, cx: &App) -> Visit {
        Visit {
            comparison: self.comparison.clone(),
            selection,
            tab: self.detail_tab,
            filter: self.insight_filter,
            database: self.selected_database_id,
            first_match: self.matches_page.saturating_sub(1) * self.matches_page_size,
            offset: self.detail_scroll.offset(),
            focus: self
                .insights_view
                .as_ref()
                .map_or(InsightFocus::All, |(view, _)| view.read(cx).focus),
        }
    }

    fn remember_visit(&mut self, cx: &App) {
        if let (Some(index), Some(selection)) = (self.history_index, self.selection) {
            self.history[index] = self.visit(selection, cx);
        }
    }

    pub(super) fn push_visit(&mut self, selection: PlayerSelection, cx: &App) {
        if self.selection == Some(selection) {
            return;
        }
        self.remember_visit(cx);
        if let Some(index) = self.history_index {
            self.history.truncate(index + 1)
        }
        self.history.push(self.visit(selection, cx));
        self.history_index = Some(self.history.len() - 1);
    }

    pub(super) fn revisit(&mut self, index: usize, cx: &mut Context<Self>) {
        self.remember_visit(cx);
        let visit = self.history[index].clone();
        self.history_index = Some(index);
        self.switch_to(visit.selection, Some(visit), false, cx);
        self.persist_players_prefs(cx);
    }

    pub(super) fn forget_profile(
        &mut self,
        selection: PlayerSelection,
        replacement: Option<Uuid>,
        cx: &mut Context<Self>,
    ) {
        let index = self.history_index.map_or(0, |i| {
            self.history[..i]
                .iter()
                .filter(|v| v.selection != selection)
                .count()
        });
        self.history.retain(|v| v.selection != selection);
        self.history_index = (!self.history.is_empty()).then(|| index.min(self.history.len() - 1));
        self.recent_profiles
            .retain(|choice| choice.player != insight_player(selection));
        let (PlayerSelection::Real(id) | PlayerSelection::Virtual(id)) = selection;
        if self.directory.favorites.contains(&id) {
            self.directory.favorites.retain(|x| *x != id);
            if let Some(new) = replacement
                && !self.directory.favorites.contains(&new)
            {
                self.directory.favorites.push(new);
            }
            self.save_directory(cx);
        }
    }

    pub(super) fn switch_to(
        &mut self,
        selection: PlayerSelection,
        visit: Option<Visit>,
        delay: bool,
        cx: &mut Context<Self>,
    ) {
        self._selection_task = None;
        self._details_task = None;
        self.comparison_task = None;
        self._matches_task = None;
        self._analyze_unrated_task = None;
        self.analyzing_unrated = false;
        self.profile_targets = None;
        self.pending_bulk_analysis = None;
        self.details = None;
        self.details_loading = false;
        self.matches.clear();
        self.matches_total = 0;
        self.matches_loading = false;
        self.rated_matches = 0;
        self.shared_ratings = RatingComparison::default();
        self.xg_reference = XgReference::default();
        let visit = visit.as_ref();
        self.comparison = visit.map(|v| v.comparison.clone()).unwrap_or_default();
        self.cancel_luck_task(cx);
        self.reset_tab_views();
        // Reset clears the previous player's opponent and follow-up filters.
        // On history navigation, restore the destination before loading its reports.
        if let Some(visit) = visit {
            self.detail_tab = visit.tab;
            self.insight_filter = visit.filter;
        }
        self.selection = Some(selection);
        self.selected_database_id = visit.and_then(|v| v.database);
        // The table's page size can change while another profile is open.
        self.matches_page = visit.map_or(1, |v| 1 + v.first_match / self.matches_page_size);
        self.restore_offset = visit.map(|v| v.offset);
        self.restore_focus = visit.map(|v| v.focus);
        self.detail_scroll.set_offset(Default::default());
        self.status_notice = None;
        self.error_message = None;
        self.conflict_message = None;
        if delay {
            self.details_loading = true;
            let timer = cx.background_executor().timer(Duration::from_millis(95));
            self._selection_task = Some(cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |ws, cx| ws.load_visit(cx));
            }));
        } else {
            self.load_visit(cx);
        }
        cx.notify();
    }

    fn load_visit(&mut self, cx: &mut Context<Self>) {
        self.load_selected_details(cx);
        // A restored comparison needs the new player's rated sides first.
        if !self.comparison.shared {
            self.load_selected_matches(cx);
        }
        self.sync_tab_views(cx);
        cx.notify();
    }

    pub(super) fn search_changed(&mut self, cx: &mut Context<Self>) {
        self.players_page = 1;
        self.open_first = false;
        self._players_task = None;
        self.players_loading = true;
        self.players.clear();
        self.players_total = 0;
        let timer = cx.background_executor().timer(Duration::from_millis(170));
        self.search_delay = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |ws, cx| ws.load_players(cx));
        }));
        cx.notify();
    }

    pub(super) fn search_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.modifiers != Default::default()
            || !matches!(event.keystroke.key.as_str(), "enter" | "down")
        {
            return;
        }
        if self.players_loading {
            self.open_first = true;
            if self.search_delay.is_some() {
                self.load_players(cx);
            }
        } else if let Some(first) = self.players.first() {
            self.select_entry(PlayerSelection::Real(first.profile.id), cx);
        } else {
            return;
        }
        self.list_focus.focus(window, cx);
        self.list_scroll.scroll_to_item(0);
        cx.stop_propagation();
    }

    pub(super) fn save_directory(&mut self, cx: &mut Context<Self>) {
        if cx.has_global::<LocalUiState>() {
            cx.update_global::<LocalUiState, _>(|state, _| {
                state.player_directory = self.directory.clone();
                #[cfg(not(test))]
                state.save_debounced(LocalUiState::default_path());
            });
        }
        self.load_shortcuts(cx);
        cx.notify();
    }

    pub(super) fn load_shortcuts(&mut self, cx: &mut Context<Self>) {
        self.shortcuts_task = None;
        let mut ids = self.directory.favorites.clone();
        if self.directory.compact {
            ids.extend(self.players.iter().map(|hit| hit.profile.id));
        }
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            self.entries.clear();
            return;
        }
        let Some(read) = spawn_facade_read(cx, move |facade| async move {
            facade.player_directory_entries(ids).await
        }) else {
            return;
        };
        self.shortcuts_task = Some(cx.spawn(async move |this, cx| {
            let Ok(entries) = read.await else { return };
            let _ = this.update(cx, |ws, cx| {
                match entries {
                    Ok(entries) => ws.entries = entries.into_iter().map(|e| (e.id, e)).collect(),
                    Err(error) => {
                        ws.error_message =
                            Some(format_domain_error(current_locale(cx), &error).into())
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn shortcuts(
        &self,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let mut choices = Vec::new();
        for id in &self.directory.favorites {
            if let Some(entry) = self.entries.get(id) {
                choices.push(CompareChoice {
                    player: InsightPlayer::Profile(*id),
                    name: format!("★ {} · {}", entry.name, platforms(&entry.platforms, locale))
                        .into(),
                });
            } else if let Some(v) = self.virtuals.iter().find(|v| v.id == *id) {
                choices.push(CompareChoice {
                    player: InsightPlayer::Virtual(*id),
                    name: format!(
                        "★ {} · {}",
                        v.name,
                        I18n::t(locale, "virtual-player", "title")
                    )
                    .into(),
                });
            }
        }
        for item in &self.recent_profiles {
            if !choices.iter().any(|c| c.player == item.player) {
                choices.push(CompareChoice {
                    player: item.player,
                    name: format!(
                        "{} · {}",
                        I18n::t(locale, "player-directory", "recentGroup"),
                        item.name
                    )
                    .into(),
                });
            }
        }
        if choices.is_empty() {
            return None;
        }
        Some(self.profile_picker(
            "player-shortcuts",
            "directoryShortcuts",
            choices,
            locale,
            window,
            cx,
        ))
    }

    pub(super) fn profile_picker(
        &self,
        id: &'static str,
        label: &'static str,
        choices: Vec<CompareChoice>,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let text = I18n::t(locale, "player-directory", label);
        searchable_select(
            id,
            choices,
            None,
            |ws: &mut Self, player, _, cx| {
                let selection = match player {
                    InsightPlayer::Profile(id) => PlayerSelection::Real(id),
                    InsightPlayer::Virtual(id) => PlayerSelection::Virtual(id),
                };
                ws.select_entry(selection, cx);
            },
            window,
            cx,
        )
        .accessibility_label(text)
        .placeholder(text)
        .search_placeholder(I18n::t(locale, "player-directory", "searchHint"))
        .into_any_element()
    }
}
