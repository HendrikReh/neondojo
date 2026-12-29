//! Top Analysis header bar:
//! - `AnalysisMatchHeader`: match identity, score, date, PRs, import warnings,
//!   retained-position badge, and Study Report handoff (`WorkspaceEvent::OpenStudyReport`).
//! - `AnalysisCatalogSelect`: Automatic vs GNUbg / NeonGammon / imported analyses,
//!   cursor-paged, zero silent cross-engine fallback, delete with `source_revision`.
//! - `GameSelector`: Prev/Next + dropdown supporting `position_count == 0` cube-only games.
//! - Inline `MatchAnalysisHeader`: Start Analysis, Options popover with live
//!   `AnalysisTimeEstimate`, active jobs strip with Cancel & 1s monotonic ETA.
//! - `TextNavBar` for the detail tabs, and **More** for the whole match.

use super::AnalysisWorkspace;
use super::jobs::MatchAnalysisJobEntity;
use super::state::{Action2Cb, ActionCb, AnalysisDetailTab, ClickCb, is_cube_only_game};
use crate::i18n::current_locale;
use crate::theme::{CONTROL_HEIGHT, NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::choice::{Choice, ChoiceGroup};
use crate::ui::engine_choices::{EnginePurpose, depth_radios, engine_radios};
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{ModalConfig, ModalSize, open_modal_dialog};
use crate::ui::searchable_select::searchable_select;
use crate::ui::text_nav::{TextNavBar, TextNavDensity, TextNavItem};
use gpui_kit::{
    Anchor, AnyElement, App, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    base::StyledExt,
    component::{
        WindowExt,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
        searchable_list::SearchableListItem,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::{
    analysis_catalog::AnalysisCatalogEntry,
    api::MatchAnalysisEngine,
    benchmarks::estimate::EstimateUnavailableReason,
    databases::DatabaseMatch,
    model::{MatchGame, MatchSummary},
};
use neondojo_i18n::{I18n, Locale, Param, format_ply, format_pr};
use uuid::Uuid;

/// Callbacks wired from `AnalysisWorkspace` into `AnalysisHeaderBar`.
#[derive(Clone)]
pub struct HeaderCallbacks {
    pub on_select_tab: ActionCb<AnalysisDetailTab>,
    pub on_toggle_catalog_menu: ActionCb<bool>,
    pub on_select_analysis: ActionCb<Option<String>>,
    pub on_load_more_catalog: ClickCb,
    pub on_delete_analysis: Action2Cb<String, i64>,
    pub on_toggle_options_popover: ActionCb<bool>,
    pub on_start_analysis: ActionCb<bool>,
    pub on_cancel_job: ActionCb<Uuid>,
    pub on_open_study_report: ActionCb<Uuid>,
    pub on_open_player: ActionCb<String>,
    pub on_open_welcome_drop: ClickCb,
    pub on_collect_cards: ClickCb,
}

/// Snapshot of header state passed to [`render_analysis_header`].
pub struct HeaderProps<'a> {
    pub match_summary: Option<&'a MatchSummary>,
    pub match_meta: Option<&'a DatabaseMatch>,
    /// Review modes and pins, in the tabs that show decisions on the board.
    pub review_tools: Option<AnyElement>,
    pub current_game_no: Option<i32>,
    pub active_tab: AnalysisDetailTab,
    pub catalog_items: &'a [AnalysisCatalogEntry],
    pub catalog_selected: Option<&'a AnalysisCatalogEntry>,
    pub catalog_selected_id: Option<&'a str>,
    pub catalog_source_revision: i64,
    pub catalog_next_cursor: Option<&'a str>,
    pub catalog_loading: bool,
    pub catalog_menu_open: bool,
    pub options_popover_open: bool,
    pub job_controller: &'a Entity<MatchAnalysisJobEntity>,
    pub callbacks: HeaderCallbacks,
    pub palette: NeonPalette,
}

/// Renders the full Analysis top header bar (Match summary + controls + popovers + running jobs).
pub fn render_analysis_header(props: HeaderProps<'_>, cx: &App) -> impl IntoElement {
    let locale = current_locale(cx);
    let p = props.palette;
    let source_available = props.match_summary.is_none_or(|m| m.source_available);
    let match_id = props.match_summary.map(|m| m.id);

    let jobs_state = props.job_controller.read(cx);
    let active_jobs = match_id
        .map(|mid| jobs_state.active_jobs_for_match(mid))
        .unwrap_or_default();
    let launch_opts = jobs_state.options.clone();
    let can_start = jobs_state.can_start_match(launch_opts.engine, launch_opts.plies);

    // 1. Top match summary row
    let title_text = props
        .match_summary
        .map(|m| {
            if m.manual_position {
                m.filename.clone()
            } else {
                format!("{} – {}", m.white, m.black)
            }
        })
        .unwrap_or_else(|| I18n::t(locale, "workspace", "analysis").to_owned());

    let mut meta_parts: Vec<String> = Vec::new();
    if let Some(meta) = props.match_meta {
        meta_parts.push(format!("#{}", meta.match_no));
        meta_parts.push(I18n::match_length(locale, meta.match_length));
        if let (Some(ws), Some(bs)) = (meta.white_score, meta.black_score) {
            meta_parts.push(format!("{ws}–{bs}"));
        }
        if let Some(date) = meta.played_on {
            meta_parts.push(crate::i18n::format_match_date_medium(locale, date));
        }
        if let Some(t) = meta.tournament.as_deref().filter(|s| !s.trim().is_empty()) {
            meta_parts.push(t.to_string());
        }
        if let Some(r) = meta.round.as_deref().filter(|s| !s.trim().is_empty()) {
            meta_parts.push(r.to_string());
        }
        if let Some(pl) = meta.place.as_deref().filter(|s| !s.trim().is_empty()) {
            meta_parts.push(pl.to_string());
        }
        if let Some(wpr) = meta.white_pr {
            meta_parts.push(format!(
                "{} {}",
                I18n::t(locale, "analysis-match-header", "whitePr"),
                format_pr(locale, wpr)
            ));
        }
        if let Some(bpr) = meta.black_pr {
            meta_parts.push(format!(
                "{} {}",
                I18n::t(locale, "analysis-match-header", "blackPr"),
                format_pr(locale, bpr)
            ));
        }
    } else if let Some(m) = props.match_summary {
        meta_parts.push(I18n::match_length(locale, m.match_length));
        meta_parts.push(I18n::format(
            locale,
            "position-browser",
            "resultCount",
            &[("count", m.position_count.into())],
        ));
    }

    let import_warnings_count = props
        .match_meta
        .map(|m| m.import_warning_count)
        .unwrap_or(0);

    let on_study = props.callbacks.on_open_study_report.clone();
    let on_welcome = props.callbacks.on_open_welcome_drop.clone();

    let title_el: AnyElement = match props.match_summary {
        Some(m) if !m.manual_position => {
            let white = m.white.clone();
            let black = m.black.clone();
            let on_white = props.callbacks.on_open_player.clone();
            let on_black = props.callbacks.on_open_player.clone();
            let tip = I18n::t(locale, "player-directory", "openPlayerProfile");
            div()
                .h_flex()
                .items_center()
                .gap(px(4.0))
                .text_panel()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(
                    gpui_kit::base::Button::new("analysis-header-white-player")
                        .p_0()
                        .text_panel()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .cursor_pointer()
                        .hover(move |s| s.text_color(p.accent).underline())
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx)
                        })
                        .on_click(move |_, window, cx| on_white(white.clone(), window, cx))
                        .child(m.white.clone()),
                )
                .child(div().text_color(p.muted).child("–"))
                .child(
                    gpui_kit::base::Button::new("analysis-header-black-player")
                        .p_0()
                        .text_panel()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .cursor_pointer()
                        .hover(move |s| s.text_color(p.accent).underline())
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx)
                        })
                        .on_click(move |_, window, cx| on_black(black.clone(), window, cx))
                        .child(m.black.clone()),
                )
                .into_any_element()
        }
        _ => div()
            .text_panel()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.text)
            .child(title_text)
            .into_any_element(),
    };

    // The analysis on display and how to make a new one.
    let catalog_selector = render_catalog_selector(
        props.catalog_selected,
        props.catalog_selected_id,
        props.catalog_items,
        props.catalog_source_revision,
        props.catalog_next_cursor,
        props.catalog_loading,
        props.catalog_menu_open,
        &props.callbacks,
        p,
        cx,
    );

    let on_start_match = props.callbacks.on_start_analysis.clone();
    let options_open = props.options_popover_open;
    let on_toggle_opts = props.callbacks.on_toggle_options_popover.clone();
    let analyze_controls = div().h_flex().items_center().gap(px(4.0)).when(
        source_available && match_id.is_some(),
        |el| {
            let start_cb = on_start_match.clone();
            let opts_cb = on_toggle_opts.clone();
            let label = if jobs_state
                .allowed_plies(launch_opts.engine)
                .contains(&launch_opts.plies)
            {
                let engine = match launch_opts.engine {
                    MatchAnalysisEngine::Gnubg => "GNUbg",
                    MatchAnalysisEngine::NeonGammonNative => "NeonGammon",
                    MatchAnalysisEngine::Tachiai => "TachiAI",
                    MatchAnalysisEngine::TachiaiEnhanced => "TachiAI Enhanced",
                    MatchAnalysisEngine::Puretd => "PureTD",
                };
                I18n::format(
                    locale,
                    "analysis-catalog",
                    "analyzeAtDepth",
                    &[
                        ("engine", Param::from(engine)),
                        (
                            "depth",
                            Param::from(format_ply(locale, launch_opts.plies as u32)),
                        ),
                    ],
                )
            } else {
                I18n::t(locale, "analysis-catalog", "analyze").to_string()
            };
            let has_complete_analysis = props
                .catalog_selected
                .is_some_and(|entry| entry.status == "completed");
            let mut analyze_btn = ActionButton::new("analysis-start-btn")
                .label(label)
                .icon(ActionIconName::Analysis)
                .disabled(!can_start)
                .palette(p)
                .on_click(move |_, w, cx| start_cb(launch_opts.scope_current_game, w, cx));
            if !has_complete_analysis {
                analyze_btn = analyze_btn.primary();
            }
            el.child(analyze_btn).child(
                ActionButton::new("analysis-options-btn")
                    .icon(ActionIconName::Settings)
                    .compact()
                    .toggle(options_open)
                    .tooltip(I18n::t(locale, "app", "analysis.matchOptions"))
                    .palette(p)
                    .on_click(move |_, w, cx| opts_cb(!options_open, w, cx)),
            )
        },
    );

    let meta = SharedString::from(meta_parts.join(" · "));
    let match_header_row = div()
        .id("analysis-match-header")
        .test_support()
        .h_flex()
        .items_center()
        .justify_between()
        .flex_wrap()
        .gap(px(8.0))
        .px(px(12.0))
        .py(px(6.0))
        .border_b_1()
        .border_color(p.border)
        .child(
            div()
                .h_flex()
                .items_center()
                .gap(px(10.0))
                // Shorten the match details before the actions need their own row.
                .flex_1()
                .min_w(px(380.0))
                .child(title_el)
                .when(
                    !source_available && !props.match_summary.is_some_and(|m| m.manual_position),
                    |el| {
                        el.child(
                            div()
                                .id("analysis-retained-badge")
                                .test_support()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(p.warning_bg)
                                .text_micro()
                                .text_color(p.warning_text)
                                .child(I18n::t(
                                    locale,
                                    "analysis-match-header",
                                    "retainedPosition",
                                )),
                        )
                    },
                )
                .when(import_warnings_count > 0, |el| {
                    el.child(
                        div()
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(p.warning_bg)
                            .text_micro()
                            .text_color(p.warning_text)
                            .child(I18n::format(
                                locale,
                                "library",
                                "importNotesCount",
                                &[("count", Param::from(import_warnings_count))],
                            )),
                    )
                })
                .child(
                    div()
                        .id("analysis-match-meta")
                        .flex_1()
                        .min_w_0()
                        .text_meta()
                        .tabular_nums()
                        .text_color(p.muted)
                        .truncate()
                        .tooltip({
                            let meta = meta.clone();
                            move |w, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(meta.clone())
                                    .build(w, cx)
                            }
                        })
                        .child(meta),
                ),
        )
        .child(
            div()
                .h_flex()
                .items_center()
                .flex_wrap()
                .gap(px(6.0))
                .child(catalog_selector)
                .child(analyze_controls)
                .when_some(match_id.filter(|_| source_available), |el, mid| {
                    let cb = on_study.clone();
                    el.child(
                        ActionButton::new("analysis-open-study-report")
                            .label(I18n::t(locale, "analysis-catalog", "studyReport"))
                            .icon(ActionIconName::Cards)
                            .ghost()
                            .palette(p)
                            .on_click(move |_, w, cx| cb(mid, w, cx)),
                    )
                })
                .child(
                    ActionButton::new("analysis-import-drop-btn")
                        .icon(ActionIconName::Import)
                        .compact()
                        .ghost()
                        .tooltip(format!("{}…", I18n::t(locale, "app", "app.importPlain")))
                        .palette(p)
                        .on_click(move |ev, w, cx| on_welcome(ev, w, cx)),
                ),
        );

    // 2. Where in the match, how to review it, and which view
    let tab_items: Vec<TextNavItem> = AnalysisDetailTab::ALL
        .into_iter()
        .filter(|tab| source_available || tab.available_when_retained())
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

    let on_tab = props.callbacks.on_select_tab.clone();
    let detail_nav = TextNavBar::new("analysis-detail-tabs", tab_items)
        .active(Some(props.active_tab.id()))
        .density(TextNavDensity::Inline)
        .palette(p)
        .on_select(move |id, w, cx| {
            if let Some(tab) = AnalysisDetailTab::parse(id) {
                on_tab(tab, w, cx);
            }
        });

    let controls_row = div()
        .h_flex()
        .items_center()
        .flex_wrap()
        .gap_x(px(20.0))
        .gap_y(px(4.0))
        .px(px(12.0))
        .py(px(6.0))
        .bg(p.surface)
        .border_b_1()
        .border_color(p.border)
        // First, so the tabs keep their place when a view has fewer tools.
        .child(detail_nav)
        .child(
            div()
                .h_flex()
                .items_center()
                .flex_wrap()
                .gap(px(8.0))
                .children(props.review_tools),
        )
        // A saved position without its match has nothing to collect.
        .when(source_available && match_id.is_some(), |el| {
            el.child(div().ml_auto().child(more_menu(&props.callbacks, locale)))
        });

    // 3. Optional Analysis Options and job feedback
    let mut root = div()
        .id("analysis-header-bar")
        .test_support()
        .v_flex()
        .w_full()
        .flex_shrink_0()
        .bg(p.surface)
        .child(match_header_row)
        .child(controls_row);

    if props.options_popover_open {
        root = root.child(render_options_popover(
            props.job_controller,
            match_id,
            props.current_game_no,
            jobs_state,
            locale,
            &props.callbacks,
            p,
        ));
    }

    if !active_jobs.is_empty() {
        root = root.child(render_active_jobs_strip(
            locale,
            &active_jobs,
            jobs_state,
            &props.callbacks,
            p,
        ));
    }

    if let Some(err) = jobs_state.last_error.as_deref() {
        root = root.child(
            div()
                .id("analysis-job-error-bar")
                .test_support()
                .px(px(12.0))
                .py(px(4.0))
                .bg(p.danger_bg)
                .text_meta()
                .text_color(p.danger_text)
                .child(err.to_string()),
        );
    }

    root
}

/// What belongs to the whole match and is needed less often.
fn more_menu(callbacks: &HeaderCallbacks, locale: Locale) -> impl IntoElement + use<> {
    let on_collect = callbacks.on_collect_cards.clone();
    Button::new("analysis-more")
        .ghost()
        .h(px(CONTROL_HEIGHT))
        .text_control()
        .label(I18n::t(locale, "workspace", "more"))
        .dropdown_caret(true)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            let on_collect = on_collect.clone();
            menu.item(
                PopupMenuItem::new(format!("{}…", I18n::t(locale, "workspace", "collectCards")))
                    .on_click(move |ev, window, cx| on_collect(ev, window, cx)),
            )
        })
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

fn render_catalog_selector(
    selected: Option<&AnalysisCatalogEntry>,
    selected_id: Option<&str>,
    items: &[AnalysisCatalogEntry],
    source_revision: i64,
    next_cursor: Option<&str>,
    loading: bool,
    menu_open: bool,
    callbacks: &HeaderCallbacks,
    p: NeonPalette,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let current_label = match (selected_id, selected) {
        (None, Some(eff)) => format!(
            "{} ({}{})",
            I18n::t(locale, "analysis-catalog", "automatic"),
            crate::review::clean_engine_label(&eff.engine),
            eff.depth
                .as_deref()
                .map(|d| format!(" · {d}"))
                .unwrap_or_default()
        ),
        (None, None) => format!(
            "{}: {}",
            I18n::t(locale, "analysis-catalog", "automatic"),
            I18n::t(locale, "profile", "empty")
        ),
        (Some(_), Some(eff)) => format!(
            "{}{}",
            crate::review::clean_engine_label(&eff.engine),
            eff.depth
                .as_deref()
                .map(|d| format!(" · {d}"))
                .unwrap_or_default()
        ),
        (Some(id), None) => id.to_string(),
    };
    let full_name = selected.map_or_else(
        || current_label.clone(),
        |eff| match &eff.depth {
            Some(depth) => format!("{} · {depth}", eff.engine),
            None => eff.engine.clone(),
        },
    );

    let on_toggle = callbacks.on_toggle_catalog_menu.clone();
    let on_select_auto = callbacks.on_select_analysis.clone();
    let on_more = callbacks.on_load_more_catalog.clone();

    gpui_kit::component::popover::Popover::new("analysis-catalog-select")
        .anchor(gpui_kit::Anchor::TopLeft)
        .open(menu_open)
        .on_open_change(move |&open, w, cx| on_toggle(open, w, cx))
        .trigger({
            ActionButton::new("catalog-dropdown-trigger")
                .label(current_label)
                .max_label_width(260.0)
                .icon(ActionIconName::Filter)
                .tooltip(full_name)
                .palette(p)
        })
        .appearance(false)
        .when(menu_open, |el| {
            el.child(
                div()
                    .id("analysis-catalog-menu")
                    .test_support()
                    .w(px(520.))
                    .max_w_full()
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .v_flex()
                    .gap(px(4.0))
                    .p(px(8.0))
                    .rounded(px(6.0))
                    .bg(p.surface_alt)
                    .border_1()
                    .border_color(p.border)
                    .child(div().text_micro().text_color(p.muted).child(I18n::t(
                        locale,
                        "analysis-catalog",
                        "analysis",
                    )))
                    .child(
                        ActionButton::new("catalog-opt-auto")
                            .label(I18n::t(locale, "analysis-catalog", "automatic"))
                            .active(selected_id.is_none())
                            .palette(p)
                            .on_click(move |_, w, cx| on_select_auto(None, w, cx)),
                    )
                    .children(items.iter().map(|entry| {
                        let eid = entry.id.clone();
                        let del_id = entry.id.clone();
                        let engine = crate::review::clean_engine_label(&entry.engine);
                        let raw_engine = entry.engine.clone();
                        let depth = entry.depth.clone().unwrap_or_else(|| "—".into());
                        let scope = entry.scope.clone();
                        let game = entry.game_no;
                        let checker = entry.checker_count;
                        let cube = entry.cube_count;
                        let caption = move |locale| {
                            let scope_label = if scope == "game" {
                                I18n::format(
                                    locale,
                                    "analysis-catalog",
                                    "game",
                                    &[(
                                        "number",
                                        game.map_or_else(|| "—".into(), |n| n.to_string()).into(),
                                    )],
                                )
                            } else {
                                I18n::t(locale, "analysis-catalog", &scope).to_string()
                            };
                            let coverage = I18n::format(
                                locale,
                                "analysis-catalog",
                                "coverage",
                                &[("checker", checker.into()), ("cube", cube.into())],
                            );
                            format!("{engine} · {depth} · {scope_label} ({coverage})")
                        };
                        let label = caption(locale);
                        let is_sel = selected_id == Some(entry.id.as_str());
                        let can_delete = entry.source == "native";
                        let on_pick = callbacks.on_select_analysis.clone();
                        let on_del = callbacks.on_delete_analysis.clone();

                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child({
                                let mut btn = ActionButton::new(SharedString::from(format!(
                                    "catalog-pick-{eid}"
                                )))
                                .label(label)
                                .wrap_label()
                                .active(is_sel)
                                .palette(p)
                                .on_click(move |_, w, cx| on_pick(Some(eid.clone()), w, cx));
                                if raw_engine.trim()
                                    != crate::review::clean_engine_label(&raw_engine)
                                {
                                    btn = btn.tooltip(raw_engine);
                                }
                                btn
                            })
                            .when(can_delete, |row| {
                                row.child(
                                    ActionButton::new(SharedString::from(format!(
                                        "catalog-del-{del_id}"
                                    )))
                                    .icon(ActionIconName::Delete)
                                    .dense_nav()
                                    .danger()
                                    .tooltip(I18n::t(locale, "analysis-catalog", "deleteAnalysis"))
                                    .palette(p)
                                    .on_click(
                                        move |_, window, cx| {
                                            open_delete_analysis_confirm(
                                                del_id.clone(),
                                                caption.clone(),
                                                source_revision,
                                                on_del.clone(),
                                                window,
                                                cx,
                                            );
                                        },
                                    ),
                                )
                            })
                    }))
                    .when(next_cursor.is_some(), |box_el| {
                        box_el.child(
                            ActionButton::new("catalog-load-more")
                                .label(if loading {
                                    I18n::t(locale, "analysis-catalog", "loading")
                                } else {
                                    I18n::t(locale, "analysis-catalog", "more")
                                })
                                .disabled(loading)
                                .palette(p)
                                .on_click(move |ev, w, cx| on_more(ev, w, cx)),
                        )
                    }),
            )
        })
}

fn open_delete_analysis_confirm(
    analysis_id: String,
    caption: impl Fn(Locale) -> String + 'static,
    source_revision: i64,
    on_confirm: Action2Cb<String, i64>,
    window: &mut Window,
    cx: &mut App,
) {
    let cfg = ModalConfig::new(crate::i18n::UiText::localized(
        "analysis-catalog",
        "deleteAnalysis",
    ))
    .size(ModalSize::Compact);
    open_modal_dialog(
        window,
        cx,
        cfg,
        move |_w: &mut Window, cx: &mut App| {
            let p = NeonTheme::current_palette(cx);
            div()
                .v_flex()
                .gap(px(8.0))
                .child(div().text_body().text_color(p.text).child(I18n::format(
                    current_locale(cx),
                    "analysis-catalog",
                    "deleteNamed",
                    &[("name", Param::from(caption(current_locale(cx))))],
                )))
                .child(div().text_meta().text_color(p.muted).child(I18n::format(
                    current_locale(cx),
                    "analysis-catalog",
                    "matchRevision",
                    &[("revision", Param::from(source_revision.to_string()))],
                )))
                .into_any_element()
        },
        Some(move |_w: &mut Window, cx: &mut App| {
            let p = NeonTheme::current_palette(cx);
            let cb = on_confirm.clone();
            let id = analysis_id.clone();
            div()
                .h_flex()
                .gap(px(8.0))
                .justify_end()
                .child(
                    ActionButton::new("confirm-del-analysis-cancel")
                        .label(I18n::t(current_locale(cx), "profile", "cancel"))
                        .palette(p)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    ActionButton::new("confirm-del-analysis-ok")
                        .label(I18n::t(current_locale(cx), "library", "delete"))
                        .danger_solid()
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            cb(id.clone(), source_revision, window, cx);
                            window.close_dialog(cx);
                        }),
                )
                .into_any_element()
        }),
        None,
    );
}

fn render_options_popover(
    job_controller: &Entity<MatchAnalysisJobEntity>,
    match_id: Option<Uuid>,
    current_game_no: Option<i32>,
    jobs: &MatchAnalysisJobEntity,
    locale: neondojo_i18n::Locale,
    callbacks: &HeaderCallbacks,
    p: NeonPalette,
) -> impl IntoElement {
    let options = &jobs.options;
    let allowed_plies = jobs.allowed_plies(options.engine);
    let can_start = jobs.can_start_match(options.engine, options.plies);
    let est_text = if jobs.estimate_loading {
        I18n::t(locale, "analysis-time-estimate", "loading").to_string()
    } else if let Some(est) = &jobs.estimate {
        if let Some(ms) = est.estimated_ms {
            let duration = I18n::format(
                locale,
                "analysis-time-estimate",
                "estimate",
                &[("duration", neondojo_i18n::format_eta(locale, ms).into())],
            );
            let moves = I18n::format(
                locale,
                "analysis-time-estimate",
                "moves",
                &[
                    ("moves", est.position_count.into()),
                    ("plies", options.plies.into()),
                ],
            );
            format!("{duration} · {moves}")
        } else {
            let key = match est.unavailable_reason {
                Some(EstimateUnavailableReason::NoMatchingBenchmark) => "no_matching_benchmark",
                Some(EstimateUnavailableReason::EngineUnavailable) => "engine_unavailable",
                Some(EstimateUnavailableReason::NoCheckerMoves) => "no_checker_moves",
                None => "unavailable",
            };
            I18n::t(locale, "analysis-time-estimate", key).to_string()
        }
    } else {
        I18n::t(locale, "analysis-catalog", "chooseDepth").to_string()
    };

    let jc_engine = job_controller.clone();
    let jc_depth = job_controller.clone();
    let jc_scope = job_controller.clone();
    let on_start = callbacks.on_start_analysis.clone();
    let cur_plies = options.plies;
    let cur_engine = options.engine;
    let cur_scope_game = options.scope_current_game;

    div()
        .id("analysis-options-popover")
        .test_support()
        .h_flex()
        .items_center()
        .justify_between()
        .flex_wrap()
        .gap(px(12.0))
        .px(px(12.0))
        .py(px(8.0))
        .bg(p.surface_alt)
        .border_b_1()
        .border_color(p.border)
        .child(
            div()
                .h_flex()
                .items_center()
                .flex_wrap()
                .gap(px(8.0))
                .child(
                    div()
                        .text_meta()
                        .text_color(p.muted)
                        .child(I18n::t(locale, "profile", "engine")),
                )
                .child(
                    engine_radios(
                        "analysis-match-engine-group",
                        EnginePurpose::Analysis,
                        &jobs.engines,
                        cur_engine,
                        locale,
                        move |&engine, _, cx| {
                            jc_engine.update(cx, |jobs, cx| {
                                jobs.set_options(
                                    engine,
                                    jobs.options.plies,
                                    jobs.options.scope_current_game,
                                    match_id,
                                    current_game_no,
                                    cx,
                                );
                            });
                        },
                    )
                    .disabled(jobs.busy_submitting),
                )
                .child(div().w(px(1.0)).h(px(16.0)).bg(p.border))
                .child(
                    div()
                        .text_meta()
                        .text_color(p.muted)
                        .child(I18n::t(locale, "profile", "plies")),
                )
                .child(
                    depth_radios(
                        "analysis-match-depth-group",
                        locale,
                        allowed_plies,
                        cur_plies,
                        move |&depth, _, cx| {
                            jc_depth.update(cx, |jobs, cx| {
                                jobs.set_options(
                                    jobs.options.engine,
                                    depth,
                                    jobs.options.scope_current_game,
                                    match_id,
                                    current_game_no,
                                    cx,
                                );
                            });
                        },
                    )
                    .disabled(jobs.busy_submitting),
                )
                .child(div().w(px(1.0)).h(px(16.0)).bg(p.border))
                .child(
                    div()
                        .text_meta()
                        .text_color(p.muted)
                        .child(I18n::t(locale, "profile", "scope")),
                )
                .child(
                    ChoiceGroup::new("analysis-match-scope-group")
                        .flex_none()
                        .selected_index(Some(usize::from(cur_scope_game)))
                        .child(I18n::t(locale, "analysis-catalog", "match"))
                        .child(
                            Choice::new(current_game_no.map_or_else(
                                || I18n::t(locale, "analysis-catalog", "currentGame").to_string(),
                                |game| {
                                    I18n::format(
                                        locale,
                                        "analysis-catalog",
                                        "game",
                                        &[("number", game.into())],
                                    )
                                },
                            ))
                            .disabled(current_game_no.is_none()),
                        )
                        .on_change(move |&index, _, cx| {
                            jc_scope.update(cx, |jobs, cx| {
                                jobs.set_options(
                                    jobs.options.engine,
                                    jobs.options.plies,
                                    index == 1,
                                    match_id,
                                    current_game_no,
                                    cx,
                                );
                            });
                        }),
                ),
        )
        .child(
            div()
                .h_flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .id("analysis-time-estimate")
                        .test_support()
                        .text_meta()
                        .tabular_nums()
                        .text_color(p.muted)
                        .child(est_text),
                )
                .child(
                    ActionButton::new("opt-start-now")
                        .disabled(!can_start)
                        .label(I18n::t(locale, "analysis-catalog", "start"))
                        .primary()
                        .palette(p)
                        .on_click(move |_, w, cx| on_start(cur_scope_game, w, cx)),
                ),
        )
}

fn render_active_jobs_strip(
    locale: Locale,
    active_jobs: &[&neondojo::model::Job],
    jobs_state: &MatchAnalysisJobEntity,
    callbacks: &HeaderCallbacks,
    p: NeonPalette,
) -> impl IntoElement {
    div()
        .id("analysis-running-jobs-bar")
        .test_support()
        .v_flex()
        .gap(px(4.0))
        .px(px(12.0))
        .py(px(6.0))
        .bg(p.selected)
        .border_b_1()
        .border_color(p.border)
        .children(active_jobs.iter().map(|job| {
            let jid = job.id;
            let engine_label = if job.engine_snapshot.engine_id == "gnubg" {
                "GNUbg"
            } else {
                crate::review::engine_display_name(&job.engine_snapshot.engine_id)
            };
            let scope = job
                .game_no
                .map(|g| I18n::format(locale, "analysis-catalog", "game", &[("number", g.into())]))
                .unwrap_or_else(|| {
                    format!(
                        "{}/{} {}",
                        job.completed_games,
                        job.total_games,
                        I18n::t(locale, "library", "games")
                    )
                });
            let eta = jobs_state
                .remaining_label(locale, jid)
                .map(|s| format!(" · {s}"))
                .unwrap_or_default();
            let cancelling = jobs_state
                .cancelling_jobs
                .get(&jid)
                .copied()
                .unwrap_or(false);
            let on_cancel = callbacks.on_cancel_job.clone();

            div()
                .h_flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_meta()
                        .tabular_nums()
                        .text_color(p.text)
                        .child(format!(
                            "{} · {engine_label} {}-ply · {scope} · {}%{eta}",
                            I18n::t(locale, "app", "matchAnalysis.running"),
                            job.plies,
                            job.progress
                        )),
                )
                .child(
                    ActionButton::new(SharedString::from(format!("cancel-job-{jid}")))
                        .label(if cancelling {
                            I18n::t(locale, "benchmark", "cancelling")
                        } else {
                            I18n::t(locale, "profile", "cancel")
                        })
                        .icon(ActionIconName::Cancel)
                        .danger()
                        .disabled(cancelling)
                        .palette(p)
                        .on_click(move |_, w, cx| on_cancel(jid, w, cx)),
                )
        }))
}
