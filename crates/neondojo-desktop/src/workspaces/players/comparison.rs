//! Profile-only comparison of complete analyses. The match history and CSV
//! use the same set of IDs, independently of the displayed job of each match.
use super::*;
use gpui_kit::component::{checkbox::Checkbox, radio::RadioGroup};
use neondojo::player_directory::compare_ratings;
use std::{collections::BTreeSet, path::PathBuf};

pub(super) fn profile_pr(locale: Locale, value: f64) -> String {
    format_decimal(locale, value, 2, 2)
}

#[derive(Clone, Default)]
pub(super) struct ComparisonFilter {
    pub(super) shared: bool,
    excluded: BTreeSet<String>,
}

impl ComparisonFilter {
    pub(super) fn calculate(
        &mut self,
        details: &SelectedDetails,
        xg: &XgReference,
    ) -> RatingComparison {
        let ratings = details
            .ratings()
            .iter()
            .chain(&xg.rating)
            .collect::<Vec<_>>();
        if ratings.len() < 2 {
            *self = Self::default();
        }
        if !self.shared {
            return RatingComparison::default();
        }
        self.excluded
            .retain(|name| ratings.iter().any(|r| r.profile == *name));
        let included = ratings
            .iter()
            .filter(|r| !self.excluded.contains(&r.profile))
            .map(|r| r.profile.clone())
            .collect();
        compare_ratings(details.rating_history().iter().chain(&xg.points), &included)
    }
}

impl PlayersWorkspace {
    pub(super) fn xg_folder(cx: &App) -> Option<PathBuf> {
        cx.try_global::<LocalUiState>()?.players.xg_folder.clone()
    }

    fn set_xg_folder(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        cx.update_global::<LocalUiState, _>(|state, _| {
            state.players.xg_folder = folder;
            #[cfg(not(test))]
            state.save_debounced(LocalUiState::default_path());
        });
        self.matches_page = 1;
        self.load_selected_details(cx);
    }

    pub(super) fn xg_control(
        &self,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let folder = Self::xg_folder(cx);
        let linked = folder.is_some();
        let t = |key| I18n::t(locale, "player-directory", key);
        let entity = cx.entity();
        ActionButton::new("player-xg-folder")
            .label(t(if linked { "xgUnlink" } else { "xgLink" }))
            .tooltip(
                folder
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| t("xgHint").to_owned()),
            )
            .palette(p)
            .on_click(move |_, _, cx| {
                entity.update(cx, |ws, cx| {
                    if linked {
                        ws.set_xg_folder(None, cx);
                        return;
                    }
                    let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
                        directories: true,
                        files: false,
                        multiple: false,
                        prompt: Some(I18n::t(locale, "player-directory", "xgLink").into()),
                    });
                    cx.spawn(async move |this, cx| {
                        if let Ok(Ok(Some(paths))) = rx.await
                            && let Some(path) = paths.into_iter().next()
                        {
                            let _ = this.update(cx, |ws, cx| ws.set_xg_folder(Some(path), cx));
                        }
                    })
                    .detach();
                });
            })
    }

    pub(super) fn xg_status(&self, locale: Locale) -> String {
        let xg = &self.xg_reference;
        let [two, three] = xg.cube_depths;
        let mut status = if let Some(rating) = &xg.rating {
            I18n::format(
                locale,
                "player-directory",
                "xgDepth",
                &[
                    ("count", Param::from(rating.match_count)),
                    ("two", Param::from(two)),
                    ("three", Param::from(three)),
                ],
            )
        } else {
            I18n::t(locale, "player-directory", "xgNoMatches").to_owned()
        };
        if xg.skipped > 0 {
            status.push_str(" · ");
            status.push_str(&I18n::format(
                locale,
                "player-directory",
                "xgSkipped",
                &[("count", Param::from(xg.skipped as i64))],
            ));
        }
        status
    }

    fn comparison_changed(&mut self, cx: &mut Context<Self>) {
        let Some(details) = &self.details else { return };
        self.shared_ratings = self.comparison.calculate(details, &self.xg_reference);
        self.matches_page = 1;
        self.matches.clear();
        self.matches_total = 0;
        self.load_selected_matches(cx);
        cx.notify();
    }

    pub(super) fn rating_table(
        &self,
        ratings: &[PlayerRating],
        rateable_count: i64,
        locale: Locale,
        p: NeonPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let shared = self.comparison.shared;
        let t = |key| I18n::t(locale, "player-directory", key);
        let pr = |value: Option<f64>| {
            value
                .map(|v| profile_pr(locale, v))
                .unwrap_or_else(|| "—".into())
        };
        let cell = |width: f32, label: String, color: Hsla| {
            div()
                .w(px(width))
                .flex_none()
                .text_right()
                .tabular_nums()
                .text_color(color)
                .child(label)
        };
        let row = || div().h_flex().gap(px(8.)).items_center().text_label();
        let header = row()
            .child(
                div()
                    .flex_1()
                    .text_color(p.muted)
                    .child(t("analysisProfile")),
            )
            .child(cell(
                148.,
                t(if shared {
                    "comparisonDecisions"
                } else {
                    "matchCoverage"
                })
                .to_owned(),
                p.muted,
            ))
            .child(cell(65., t("prTrendTotal").to_owned(), p.muted))
            .child(cell(90., t("prTrendChecker").to_owned(), p.muted))
            .child(cell(60., t("prTrendCube").to_owned(), p.muted));

        let ratings = ratings
            .iter()
            .chain(&self.xg_reference.rating)
            .collect::<Vec<_>>();
        let rows = ratings.iter().copied().enumerate().map(|(index, full)| {
            let name = full.profile.clone();
            let entity = cx.entity();
            let rating = if shared {
                self.shared_ratings.ratings.get(&name)
            } else {
                Some(full)
            };
            let label = if shared {
                Checkbox::new(SharedString::from(format!("player-pr-include-{index}")))
                    .label(name.clone())
                    .checked(!self.comparison.excluded.contains(&name))
                    .on_change(move |&checked, _, cx| {
                        entity.update(cx, |ws, cx| {
                            if checked {
                                ws.comparison.excluded.remove(&name);
                            } else {
                                ws.comparison.excluded.insert(name.clone());
                            }
                            ws.comparison_changed(cx);
                        });
                    })
                    .into_any_element()
            } else {
                div().child(name).into_any_element()
            };
            let count = if shared {
                rating.map_or_else(|| "—".to_owned(), |r| format_int(locale, r.decisions))
            } else {
                format!(
                    "{} / {}",
                    format_int(locale, full.match_count),
                    format_int(locale, rateable_count)
                )
            };
            row()
                .child(div().flex_1().min_w_0().text_color(p.text).child(label))
                .child(cell(148., count, p.muted))
                .child(cell(65., pr(rating.map(|r| r.value)), p.accent))
                .child(cell(
                    90.,
                    pr(rating.and_then(|r| r.checker_value)),
                    checker_series_color(p),
                ))
                .child(cell(
                    60.,
                    pr(rating.and_then(|r| r.cube_value)),
                    cube_series_color(p),
                ))
        });
        let entity = cx.entity();
        div()
            .v_flex()
            .gap(px(8.))
            .when(ratings.len() >= 2, |table| {
                table
                    .child(
                        row()
                            .flex_wrap()
                            .child(div().text_color(p.muted).child(t("comparisonGroup")))
                            .child(
                                RadioGroup::horizontal("player-pr-group")
                                    .flex_none()
                                    .selected_index(Some(usize::from(shared)))
                                    .children([t("comparisonAll"), t("comparisonShared")])
                                    .on_change(move |&index, _, cx| {
                                        entity.update(cx, |ws, cx| {
                                            ws.comparison.shared = index == 1;
                                            ws.comparison_changed(cx);
                                        });
                                    }),
                            )
                            .when(shared, |controls| {
                                let count = self.shared_ratings.match_ids.len() as i64;
                                let status =
                                    if ratings.len().saturating_sub(self.comparison.excluded.len())
                                        < 2
                                    {
                                        t("comparisonSelect").to_owned()
                                    } else if count == 0 {
                                        t("comparisonEmpty").to_owned()
                                    } else {
                                        I18n::format(
                                            locale,
                                            "player-directory",
                                            "comparisonCount",
                                            &[("count", Param::from(count))],
                                        )
                                    };
                                controls.child(div().text_color(p.accent).child(status))
                            }),
                    )
                    .when(shared, |table| {
                        table.child(
                            div()
                                .text_meta()
                                .text_color(p.muted)
                                .child(t("comparisonHint")),
                        )
                    })
            })
            .child(header)
            .children(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comparison_group_shows_two_decimal_places_in_both_locales() {
        assert_eq!(profile_pr(Locale::En, 26.714579), "26.71");
        assert_eq!(profile_pr(Locale::De, 26.714579), "26,71");
        assert_eq!(profile_pr(Locale::De, 4.2), "4,20");
        assert_eq!(profile_pr(Locale::En, 0.), "0.00");
    }
}
