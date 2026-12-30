//! The one row at the top of Analysis: who played, the result, the tabs and **Match**.
//! Below it, one line for each running analysis of the match.
//! - `GameSelector`: Prev/Next + dropdown supporting `position_count == 0` cube-only games.

use super::state::{AnalysisDetailTab, is_cube_only_game};
use super::{AnalysisWorkspace, MatchAnalysisJobEntity};
use crate::i18n::current_locale;
use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::icons::ActionIconName;
use crate::ui::searchable_select::searchable_select;
use crate::ui::text_nav::{TextNavBar, TextNavDensity, TextNavItem};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    base::StyledExt,
    component::{progress::Progress, searchable_list::SearchableListItem, tooltip::Tooltip},
    div, px,
};
use neondojo::{
    databases::DatabaseMatch,
    model::{Job, MatchGame, MatchSummary},
};
use neondojo_i18n::{I18n, Locale, format_ply};

/// The players, or the name of a position that somebody set up.
pub(super) fn match_title(summary: &MatchSummary) -> String {
    if summary.manual_position {
        summary.filename.clone()
    } else {
        format!("{} – {}", summary.white, summary.black)
    }
}

/// The final score, White first like the names.
pub(super) fn match_result(meta: &DatabaseMatch) -> Option<String> {
    Some(format!("{}–{}", meta.white_score?, meta.black_score?))
}

/// A short warning next to the names. Its tooltip has the full text.
fn badge(id: &'static str, text: String, p: NeonPalette) -> impl IntoElement {
    let full = SharedString::from(text.clone());
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .min_w(px(60.))
        .px(px(6.))
        .py(px(2.))
        .rounded(px(4.))
        .bg(p.warning_bg)
        .text_micro()
        .text_color(p.warning_text)
        .truncate()
        .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
        .child(text)
}

impl AnalysisWorkspace {
    pub(super) fn header(&self, p: NeonPalette, cx: &mut Context<Self>) -> AnyElement {
        let locale = current_locale(cx);
        let jobs = self.job_controller.read(cx);
        let running: Vec<_> = self
            .match_id
            .map(|id| jobs.active_jobs_for_match(id))
            .unwrap_or_default()
            .into_iter()
            .cloned()
            .collect();
        let error = jobs.last_error.clone();
        div()
            .id("analysis-header-bar")
            .test_support()
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .bg(p.surface)
            .border_b_1()
            .border_color(p.border)
            .child(self.header_row(locale, p, cx))
            .children(
                running
                    .iter()
                    .map(|job| self.running_job(job, locale, p, cx)),
            )
            .children(error.map(|error| {
                div()
                    .id("analysis-job-error-bar")
                    .test_support()
                    .px(px(12.))
                    .py(px(4.))
                    .bg(p.danger_bg)
                    .text_meta()
                    .text_color(p.danger_text)
                    .child(error)
            }))
            .into_any_element()
    }

    fn header_row(
        &self,
        locale: Locale,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let summary = self.match_summary.as_ref();
        let result = self.match_meta.as_ref().and_then(match_result);
        let orphaned = summary.is_some_and(|m| !m.source_available && !m.manual_position);
        let notes = self.match_meta.as_ref().map(|m| m.import_warning_count);
        div()
            .id("analysis-match-header")
            .test_support()
            .h_flex()
            .items_center()
            .gap(px(20.))
            .px(px(12.))
            .py(px(6.))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(10.))
                    .flex_1()
                    .min_w_0()
                    .child(self.header_title(locale, p, cx))
                    .children(result.map(|result| {
                        div()
                            .id("analysis-match-result")
                            .test_support()
                            .aria_label(result.clone())
                            .flex_shrink_0()
                            .text_panel()
                            .tabular_nums()
                            .text_color(p.muted)
                            .child(result)
                    }))
                    .children(orphaned.then(|| {
                        let text = I18n::t(locale, "analysis-match-header", "retainedPosition");
                        badge("analysis-retained-badge", text.into(), p)
                    }))
                    .children(notes.filter(|&count| count > 0).map(|count| {
                        let count = [("count", count.into())];
                        let text = I18n::format(locale, "library", "importNotesCount", &count);
                        badge("analysis-import-notes-badge", text, p)
                    })),
            )
            .child(self.header_tabs(locale, p, cx))
            .children(self.match_menu(locale, cx))
    }

    /// The names lead to the players.
    fn header_title(
        &self,
        locale: Locale,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let title = div()
            .h_flex()
            .items_center()
            .gap(px(4.))
            .min_w_0()
            .text_panel()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.text);
        let summary = match self.match_summary.as_ref() {
            Some(summary) if !summary.manual_position => summary,
            summary => {
                let name = summary.map_or_else(
                    || I18n::t(locale, "workspace", "analysis").to_owned(),
                    match_title,
                );
                return title.child(div().min_w_0().truncate().child(name));
            }
        };
        let player = |id: &'static str, name: &str, cx: &mut Context<Self>| {
            let opens = I18n::t(locale, "player-directory", "openPlayerProfile");
            // A long name is cut off, so the tooltip repeats it.
            let tip = SharedString::from(format!("{name} · {opens}"));
            let open = name.to_owned();
            gpui_kit::base::Button::new(id)
                .aria_label(SharedString::from(name.to_owned()))
                .p_0()
                .min_w_0()
                .text_panel()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .cursor_pointer()
                .hover(move |s| s.text_color(p.accent).underline())
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_click(cx.listener(move |_, _, _, cx| {
                    crate::events::open_player_by_name(open.clone(), None, false, cx);
                }))
                .child(div().min_w_0().truncate().child(name.to_owned()))
        };
        title
            .child(player("analysis-header-white-player", &summary.white, cx))
            .child(div().text_color(p.muted).child("–"))
            .child(player("analysis-header-black-player", &summary.black, cx))
    }

    fn header_tabs(
        &self,
        locale: Locale,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let whole = self.source_available();
        let tabs = AnalysisDetailTab::ALL
            .into_iter()
            .filter(|tab| whole || tab.available_when_retained())
            .map(|tab| {
                let label = match tab {
                    AnalysisDetailTab::Review => I18n::t(locale, "answer", "review"),
                    AnalysisDetailTab::Statistics => I18n::t(locale, "review-statistics", "tab"),
                    AnalysisDetailTab::Notes => I18n::t(locale, "workspace", "notes"),
                };
                TextNavItem::new(tab.id(), label)
                    .element_id(SharedString::from(format!("analysis-tab-{}", tab.id())))
            })
            .collect();
        let workspace = cx.weak_entity();
        TextNavBar::new("analysis-detail-tabs", tabs)
            .active(Some(self.active_tab.id()))
            .density(TextNavDensity::Inline)
            .palette(p)
            .on_select(move |id, window, cx| {
                if let Some(tab) = AnalysisDetailTab::parse(id) {
                    let _ = workspace.update(cx, |ws, cx| ws.select_detail_tab(tab, window, cx));
                }
            })
    }

    /// What runs, how far it is and the way to stop it, in one line.
    fn running_job(
        &self,
        job: &Job,
        locale: Locale,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = job.id;
        let jobs = self.job_controller.read(cx);
        let cancelling = jobs.cancelling_jobs.get(&id).copied().unwrap_or(false);
        let text = running_text(job, jobs, locale);
        div()
            .id(SharedString::from(format!("analysis-job-{id}")))
            .test_support()
            .aria_label(text.clone())
            .h_flex()
            .items_center()
            .gap(px(12.))
            .px(px(12.))
            .pb(px(4.))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_meta()
                    .tabular_nums()
                    .text_color(p.muted)
                    .child(text),
            )
            .child(
                div().flex_1().min_w(px(80.)).child(
                    Progress::new(SharedString::from(format!("analysis-job-progress-{id}")))
                        .h(px(3.))
                        .value(job.progress as f32),
                ),
            )
            .child(
                ActionButton::new(SharedString::from(format!("cancel-job-{id}")))
                    .label(if cancelling {
                        I18n::t(locale, "benchmark", "cancelling")
                    } else {
                        I18n::t(locale, "profile", "cancel")
                    })
                    .ghost()
                    .disabled(cancelling)
                    .palette(p)
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        ws.job_controller
                            .update(cx, |jobs, cx| jobs.cancel_job(id, cx));
                    })),
            )
    }
}

fn running_text(job: &Job, jobs: &MatchAnalysisJobEntity, locale: Locale) -> String {
    let engine = crate::review::engine_display_name(&job.engine_snapshot.engine_id);
    let scope = match job.game_no {
        Some(game) => I18n::format(
            locale,
            "analysis-catalog",
            "game",
            &[("number", game.into())],
        ),
        None => format!(
            "{}/{} {}",
            job.completed_games,
            job.total_games,
            I18n::t(locale, "library", "games")
        ),
    };
    let mut text = format!(
        "{} {engine} {} · {scope} · {}%",
        I18n::t(locale, "app", "matchAnalysis.running"),
        format_ply(locale, job.plies as u32),
        job.progress
    );
    if let Some(remaining) = jobs.remaining_label(locale, job.id) {
        text.push_str(" · ");
        text.push_str(&remaining);
    }
    text
}

#[derive(Clone, Hash)]
struct HeaderGameOption {
    number: i32,
    summary: SharedString,
    details: SharedString,
}

impl HeaderGameOption {
    fn new(game: &MatchGame, total: usize, locale: Locale) -> Self {
        let mut summary = format!(
            "{} {}/{} ({}–{})",
            I18n::t(locale, "library", "game"),
            game.game_no,
            total,
            game.white_score,
            game.black_score
        );
        let mut details = I18n::format(
            locale,
            "app",
            "games.option",
            &[
                ("game", game.game_no.into()),
                ("white", game.white_score.into()),
                ("black", game.black_score.into()),
                ("moves", game.position_count.into()),
            ],
        );
        for caption in [&mut summary, &mut details] {
            if game.crawford {
                caption.push_str(" · Crawford");
            }
            if is_cube_only_game(game) {
                caption.push_str(" · ");
                caption.push_str(I18n::t(locale, "analysis-catalog", "cubeOnly"));
            }
        }
        Self {
            number: game.game_no,
            summary: summary.into(),
            details: details.into(),
        }
    }
}

impl SearchableListItem for HeaderGameOption {
    type Value = i32;

    fn title(&self) -> SharedString {
        self.details.clone()
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(self.summary.clone().into_any_element())
    }

    fn value(&self) -> &i32 {
        &self.number
    }
}

impl AnalysisWorkspace {
    pub(super) fn render_game_selector(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let locale = current_locale(cx);
        let index = self
            .games
            .iter()
            .position(|g| Some(g.game_no) == self.current_game_no)
            .unwrap_or(0);
        let selected = self.games.get(index).map(|g| g.game_no);
        let previous = index.checked_sub(1).map(|i| self.games[i].game_no);
        let next = self.games.get(index + 1).map(|g| g.game_no);
        let select = window
            .with_id(("analysis-game-match", self.match_epoch), |window| {
                searchable_select(
                    "game-dropdown-trigger",
                    self.games
                        .iter()
                        .map(|g| HeaderGameOption::new(g, self.games.len(), locale))
                        .collect(),
                    selected,
                    |ws, number, window, cx| ws.select_game(number, None, window, cx),
                    window,
                    cx,
                )
            })
            .accessibility_label(I18n::t(locale, "app", "games.choose"))
            .placeholder(I18n::t(locale, "analysis-catalog", "noGames"))
            .search_placeholder(I18n::t(locale, "app", "games.search"))
            .menu_width(px(340.))
            .disabled(self.games.is_empty());
        let arrow = |id: &'static str, icon, key, target: Option<i32>| {
            ActionButton::new(id)
                .icon(icon)
                .dense_nav()
                .disabled(target.is_none())
                .tooltip(I18n::t(locale, "app", key))
                .on_click(cx.listener(move |ws, _, window, cx| {
                    if let Some(number) = target {
                        ws.select_game(number, None, window, cx);
                    }
                }))
        };
        div()
            .id("analysis-game-selector")
            .test_support()
            .h_flex()
            .items_center()
            .gap(px(4.))
            .child(arrow(
                "game-prev-btn",
                ActionIconName::Back,
                "games.previous",
                previous,
            ))
            .child(div().flex_1().min_w_0().h_8().child(select))
            .child(arrow(
                "game-next-btn",
                ActionIconName::Next,
                "games.next",
                next,
            ))
    }
}
