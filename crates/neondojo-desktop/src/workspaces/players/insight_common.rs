//! Shared pieces of the player Stats and Insights tabs: unified filter bar,
//! persisted preference enums, stretched KPI tiles, card frames, tooltips, and
//! localized domain labels.

use crate::events::{DecisionSearchPreset, WorkspaceEvent};
use crate::local_state::PlayersUiPrefs;
use crate::theme::{NeonPalette, NeonTypographyExt, ResolvedMode, RgbHex};
use crate::ui::choice::ChoiceGroup;
use crate::ui::filter_radios;
use crate::ui::icons::{ActionIconName, action_icon};
use crate::workspaces::library::state::database_display_name;
use chrono::{Days, Local, Months, NaiveDate};
use gpui_kit::{
    AnyElement, App, AppContext, Div, Entity, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window,
    base::StyledExt,
    component::{
        checkbox::Checkbox,
        searchable_list::SearchableListItem,
        select::{SearchableVec, Select, SelectEvent, SelectState},
        tooltip::Tooltip,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::checker_themes::{CheckerTheme, CoachNote};
use neondojo::databases::Database;
use neondojo::player_insights::{
    AnalysisSourceMix, InsightCategory, InsightPlayer, MatchFormatFilter, PlayerStatsQuery,
    ScoreSituation,
};
use neondojo::recurring_mistakes::MistakeKind;
use neondojo_i18n::{I18n, Locale, Param, format_pr, format_signed_decimal};
use std::cell::{Cell, RefCell};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use uuid::Uuid;

use super::summary::PlayerSelection;

type BoxedFilterFn = Box<dyn Fn(StatsFilter, &mut Window, &mut App) + 'static>;
type FilterCallback = Rc<RefCell<BoxedFilterFn>>;

/// Tab-local preference updates persisted into [`PlayersUiPrefs`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PlayersPrefUpdate {
    DicePhase(String),
    LuckMode(String),
    RankingMode(String),
    RadarCapped(bool),
}

/// What the Stats and Insights tabs ask of the Players workspace.
#[derive(Debug, Clone)]
pub(super) enum PlayerDetailEvent {
    /// Select another player profile (real or virtual).
    OpenPlayer(PlayerSelection),
    /// Open a match in Analysis.
    OpenMatch(Uuid),
    /// Switch to Insights comparing the current player against this profile.
    CompareWith(PlayerSelection),
    /// Trigger in-place bulk analysis of unrated matches for the selected player.
    AnalyzeUnrated(Vec<Uuid>),
    LuckUpdated(StatsFilter, Option<f64>, usize, usize),
    /// Open Positions → All Analyzed Decisions with a pre-filled filter preset.
    SearchDecisions(DecisionSearchPreset),
    /// Start or resume background luck calculation.
    StartLuckCalculation,
    /// Persist a tab-level UI preference (`dice_phase`, `luck_mode`, `ranking_mode`, `radar_capped`).
    PrefChanged(PlayersPrefUpdate),
    /// Open a decision or trigger another cross-workspace event.
    Workspace(Box<WorkspaceEvent>),
    /// Keep the other tab on the same filters.
    FilterChanged(StatsFilter),
}

/// A string of the Stats and Insights catalog group.
pub(super) fn t(locale: Locale, key: &'static str) -> &'static str {
    I18n::t(locale, "player-insights", key)
}

/// The player a selection counts.
pub(super) fn insight_player(selection: PlayerSelection) -> InsightPlayer {
    match selection {
        PlayerSelection::Real(id) => InsightPlayer::Profile(id),
        PlayerSelection::Virtual(id) => InsightPlayer::Virtual(id),
    }
}

/// How far back Stats and Insights count; `None` counts every match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StatsPeriod {
    Year,
    Quarter,
    Month,
}

impl StatsPeriod {
    pub const ALL: [Self; 3] = [Self::Year, Self::Quarter, Self::Month];

    /// The first played date counted.
    pub fn since(self, today: NaiveDate) -> Option<NaiveDate> {
        match self {
            Self::Year => today.checked_sub_months(Months::new(12)),
            Self::Quarter => today.checked_sub_days(Days::new(90)),
            Self::Month => today.checked_sub_days(Days::new(30)),
        }
    }

    pub fn as_pref_str(self) -> &'static str {
        match self {
            Self::Year => "year",
            Self::Quarter => "quarter",
            Self::Month => "month",
        }
    }

    pub fn from_pref_str(value: &str) -> Option<Self> {
        match value {
            "year" => Some(Self::Year),
            "quarter" => Some(Self::Quarter),
            "month" => Some(Self::Month),
            _ => None,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Year => "periodYear",
            Self::Quarter => "periodQuarter",
            Self::Month => "periodMonth",
        }
    }
}

/// Dice phase selection in the Stats Dice card (`All` aggregates Opening + Contact + Race).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum DicePhaseFilter {
    #[default]
    All,
    Opening,
    Contact,
    Race,
}

impl DicePhaseFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Opening, Self::Contact, Self::Race];

    pub fn as_pref_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Opening => "opening",
            Self::Contact => "contact",
            Self::Race => "race",
        }
    }

    pub fn from_pref_str(value: &str) -> Self {
        match value {
            "opening" => Self::Opening,
            "contact" => Self::Contact,
            "race" => Self::Race,
            _ => Self::All,
        }
    }

    pub fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::All => I18n::t(locale, "app", "moveHistory.allShort"),
            Self::Opening => t(locale, "phaseOpening"),
            Self::Contact => t(locale, "phaseContact"),
            Self::Race => t(locale, "phaseRace"),
        }
    }
}

/// Luck chart display mode in the Stats Luck card.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum LuckChartMode {
    #[default]
    PerMatch,
    PerGame,
    Per100Rolls,
    Cumulative,
}

impl LuckChartMode {
    pub const ALL: [Self; 4] = [
        Self::PerMatch,
        Self::PerGame,
        Self::Per100Rolls,
        Self::Cumulative,
    ];

    pub fn as_pref_str(self) -> &'static str {
        match self {
            Self::PerMatch => "per_match",
            Self::PerGame => "per_game",
            Self::Per100Rolls => "per_100_rolls",
            Self::Cumulative => "cumulative",
        }
    }

    pub fn from_pref_str(value: &str) -> Self {
        match value {
            "per_game" => Self::PerGame,
            "per_100_rolls" => Self::Per100Rolls,
            "cumulative" => Self::Cumulative,
            _ => Self::PerMatch,
        }
    }

    pub fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::PerMatch => t(locale, "luckPerMatch"),
            Self::PerGame => t(locale, "luckPerGame"),
            Self::Per100Rolls => t(locale, "luckPer100Rolls"),
            Self::Cumulative => t(locale, "luckCumulative"),
        }
    }
}

/// Ranking mode in the Insights tab (`Absolute` PR cost vs `Impact` relative to opponents).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum RankingMode {
    #[default]
    Absolute,
    Rate,
    Impact,
}

impl RankingMode {
    pub const ALL: [Self; 3] = [Self::Absolute, Self::Rate, Self::Impact];

    pub fn as_pref_str(self) -> &'static str {
        match self {
            Self::Absolute => "absolute",
            Self::Rate => "rate",
            Self::Impact => "impact",
        }
    }

    pub fn from_pref_str(value: &str) -> Self {
        match value {
            "rate" => Self::Rate,
            "impact" => Self::Impact,
            _ => Self::Absolute,
        }
    }

    pub fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::Absolute => t(locale, "rankingAbsolute"),
            Self::Rate => t(locale, "rankingRate"),
            Self::Impact => t(locale, "rankingImpact"),
        }
    }

    /// Sorts error groups by the loss and impact that `figures` returns, largest first.
    /// `Rate` ranks them by loss, like `Absolute`.
    pub fn sort_errors<T>(self, rows: &mut [T], figures: impl Fn(&T) -> (f64, Option<f64>)) {
        let key = |row: &T| match (self, figures(row)) {
            (Self::Absolute | Self::Rate, (loss, _)) => loss,
            (Self::Impact, (_, impact)) => impact.unwrap_or(f64::MIN),
        };
        rows.sort_by(|a, b| key(b).total_cmp(&key(a)));
    }
}

/// Takes over the databases for the filter bar. Returns whether the bar changes.
pub(super) fn replace_databases(current: &mut Vec<Database>, next: Vec<Database>) -> bool {
    let changed = current
        .iter()
        .map(|d| (d.id, &d.name))
        .ne(next.iter().map(|d| (d.id, &d.name)));
    if changed {
        *current = next;
    }
    changed
}

/// Non-evaluative series color for Checker PR (matches `rating_trend.rs`).
pub(super) fn checker_series_color(p: NeonPalette) -> Hsla {
    match p.mode {
        ResolvedMode::Light => RgbHex(0x0e7490).to_hsla(),
        ResolvedMode::Dark => RgbHex(0x67e8f9).to_hsla(),
    }
}

/// Non-evaluative series color for Cube PR (matches `rating_trend.rs`).
pub(super) fn cube_series_color(p: NeonPalette) -> Hsla {
    match p.mode {
        ResolvedMode::Light => RgbHex(0x5b50a6).to_hsla(),
        ResolvedMode::Dark => RgbHex(0xb8a8ff).to_hsla(),
    }
}

/// The filters both Stats and Insights share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct StatsFilter {
    pub rating_profile: Option<Uuid>,
    pub period: Option<StatsPeriod>,
    pub independent_only: bool,
    pub database_id: Option<Uuid>,
    pub format: MatchFormatFilter,
    pub last_n_matches: Option<usize>,
    pub opponent: Option<Uuid>,
    pub added_after: Option<i64>,
}

impl StatsFilter {
    pub fn since(self) -> Option<NaiveDate> {
        self.period
            .and_then(|period| period.since(Local::now().date_naive()))
    }

    pub fn query(self, player: InsightPlayer) -> PlayerStatsQuery {
        PlayerStatsQuery {
            player,
            rating_profile: self.rating_profile,
            since: self.since(),
            independent_only: self.independent_only,
            database_id: self.database_id,
            format: self.format,
            last_n_matches: self.last_n_matches,
            opponent: self.opponent,
            added_after: self.added_after,
            ..PlayerStatsQuery::new(player)
        }
    }

    pub fn from_prefs(prefs: &PlayersUiPrefs) -> Self {
        let format = match prefs.format_filter.as_str() {
            "match" => MatchFormatFilter::MatchPlay,
            "money" => MatchFormatFilter::Money,
            value => value
                .strip_prefix("points-")
                .and_then(|v| v.parse().ok())
                .map_or(MatchFormatFilter::All, MatchFormatFilter::ExactLength),
        };
        Self {
            rating_profile: prefs.rating_profile,
            period: StatsPeriod::from_pref_str(&prefs.period),
            independent_only: prefs.independent_only,
            database_id: prefs
                .database_id
                .as_deref()
                .and_then(|raw| Uuid::parse_str(raw).ok()),
            format,
            last_n_matches: prefs.last_n_matches.filter(|&n| n > 0),
            opponent: None,
            added_after: None,
        }
    }

    pub fn write_to_prefs(self, prefs: &mut PlayersUiPrefs) {
        prefs.rating_profile = self.rating_profile;
        prefs.period = self
            .period
            .map_or("all", StatsPeriod::as_pref_str)
            .to_owned();
        prefs.independent_only = self.independent_only;
        prefs.database_id = self.database_id.map(|id| id.to_string());
        prefs.format_filter = match self.format {
            MatchFormatFilter::MatchPlay => "match",
            MatchFormatFilter::Money => "money",
            MatchFormatFilter::All | MatchFormatFilter::ExactLength(_) => "all",
        }
        .to_owned();
        if let MatchFormatFilter::ExactLength(n) = self.format {
            prefs.format_filter = format!("points-{n}");
        }
        prefs.last_n_matches = self.last_n_matches.filter(|&n| n > 0);
    }
}

/// Configuration for the shared Stats/Insights [`filter_bar`].
pub(super) struct FilterBarOptions<'a> {
    pub id: &'static str,
    pub filter: StatsFilter,
    pub databases: &'a [Database],
    pub analysis_sources: Option<AnalysisSourceMix>,
    pub loading: bool,
    pub extra_slot: Option<AnyElement>,
}

#[derive(Clone)]
struct DatabaseFilterChoice {
    id: Option<Uuid>,
    name: SharedString,
}

impl SearchableListItem for DatabaseFilterChoice {
    type Value = Option<Uuid>;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.id
    }
}

const FORMAT_CHOICES: [MatchFormatFilter; 3] = [
    MatchFormatFilter::All,
    MatchFormatFilter::MatchPlay,
    MatchFormatFilter::Money,
];
const LAST_N_CHOICES: [Option<usize>; 3] = [None, Some(25), Some(50)];

/// Unified single-row wrapping filter bar shared by Stats and Insights.
pub(super) fn filter_bar(
    opts: FilterBarOptions<'_>,
    locale: Locale,
    p: NeonPalette,
    window: &mut Window,
    cx: &mut App,
    on_change: impl Fn(StatsFilter, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let id = opts.id;
    let filter = opts.filter;

    let on_period = on_change.clone();
    let periods: ChoiceGroup = filter_radios(
        id,
        &StatsPeriod::ALL,
        filter.period,
        t(locale, "periodAll"),
        |period| t(locale, period.key()).into(),
        move |period, window, cx| {
            on_period(
                StatsFilter {
                    period: *period,
                    ..filter
                },
                window,
                cx,
            )
        },
    );

    let on_format = on_change.clone();
    let format_radios = ChoiceGroup::new(SharedString::from(format!("{id}-format")))
        .flex_none()
        .selected_index(FORMAT_CHOICES.iter().position(|&f| f == filter.format))
        .children(FORMAT_CHOICES.iter().map(|fmt| {
            I18n::t(
                locale,
                "player-directory",
                match fmt {
                    MatchFormatFilter::All => "allFormats",
                    MatchFormatFilter::MatchPlay => "matchPlayOnly",
                    MatchFormatFilter::Money => "moneyOnly",
                    MatchFormatFilter::ExactLength(_) => "allFormats",
                },
            )
        }))
        .on_change(move |&index, window, cx| {
            on_format(
                StatsFilter {
                    format: FORMAT_CHOICES[index],
                    ..filter
                },
                window,
                cx,
            );
        });

    let on_last_n = on_change.clone();
    let last_n_radios = ChoiceGroup::new(SharedString::from(format!("{id}-last-n")))
        .flex_none()
        .label(I18n::t(locale, "player-directory", "matches"))
        .selected_index(
            LAST_N_CHOICES
                .iter()
                .position(|&count| count == filter.last_n_matches),
        )
        .children(LAST_N_CHOICES.iter().map(|count| match count {
            None => I18n::t(locale, "app", "moveHistory.allShort").to_owned(),
            Some(n) => I18n::format(
                locale,
                "player-directory",
                "lastMatches",
                &[("count", Param::from(*n as i64))],
            ),
        }))
        .on_change(move |&index, window, cx| {
            on_last_n(
                StatsFilter {
                    last_n_matches: LAST_N_CHOICES[index],
                    ..filter
                },
                window,
                cx,
            );
        });

    let db_select = (!opts.databases.is_empty()).then(|| {
        let all_label = I18n::t(locale, "player-directory", "allDatabases");
        let mut hasher = DefaultHasher::new();
        id.hash(&mut hasher);
        all_label.hash(&mut hasher);
        for db in opts.databases {
            db.id.hash(&mut hasher);
            db.name.hash(&mut hasher);
        }
        let state_key = (id, hasher.finish());
        let db_id = SharedString::from(format!("{id}-database"));
        let on_db: BoxedFilterFn = Box::new(on_change.clone());

        struct DatabaseFilterState {
            select: Entity<SelectState<SearchableVec<DatabaseFilterChoice>>>,
            filter: Rc<Cell<StatsFilter>>,
            callback: FilterCallback,
        }

        let holder = window.use_keyed_state(state_key, cx, |window, cx| {
            let filter_cell = Rc::new(Cell::new(filter));
            let cb_slot: FilterCallback = Rc::new(RefCell::new(on_db));
            let options: Vec<DatabaseFilterChoice> = std::iter::once(DatabaseFilterChoice {
                id: None,
                name: all_label.into(),
            })
            .chain(opts.databases.iter().map(|db| DatabaseFilterChoice {
                id: Some(db.id),
                name: database_display_name(db, locale).into(),
            }))
            .collect();
            let select_entity = cx.new(|cx| {
                SelectState::new(SearchableVec::new(options), None, window, cx).searchable(true)
            });
            let fc = Rc::clone(&filter_cell);
            let cbs = Rc::clone(&cb_slot);
            window
                .subscribe(
                    &select_entity,
                    cx,
                    move |_,
                          event: &SelectEvent<SearchableVec<DatabaseFilterChoice>>,
                          window,
                          cx| {
                        if let SelectEvent::Confirm(Some(db_opt)) = event {
                            let next = StatsFilter {
                                database_id: *db_opt,
                                ..fc.get()
                            };
                            (cbs.borrow())(next, window, cx);
                        }
                    },
                )
                .detach();
            DatabaseFilterState {
                select: select_entity,
                filter: filter_cell,
                callback: cb_slot,
            }
        });

        let select_state = {
            let h = holder.read(cx);
            h.filter.set(filter);
            *h.callback.borrow_mut() = Box::new(on_change.clone());
            h.select.clone()
        };

        let missing = filter
            .database_id
            .is_some_and(|selected| !opts.databases.iter().any(|db| db.id == selected));
        let available = (!missing).then_some(filter.database_id);
        if select_state.read(cx).selected_value().copied() != available {
            select_state.update(cx, |state, cx| match available {
                Some(scope) => state.set_selected_value(&scope, window, cx),
                None => state.set_selected_index(None, window, cx),
            });
        }

        div().w(px(180.0)).flex_none().child(
            Select::new(&select_state)
                .id(db_id)
                .accessibility_label(I18n::t(locale, "recurring-mistakes", "database"))
                .placeholder(all_label)
                .search_placeholder(I18n::t(locale, "recurring-mistakes", "searchDatabases")),
        )
    });

    let mixed_pill = opts.analysis_sources.filter(|m| m.is_mixed()).map(|mix| {
        let hint: SharedString = I18n::t(locale, "player-directory", "mixedSourcesHint").into();
        let summary = format!("{}/{}", mix.native_matches, mix.imported_matches);
        div()
            .id(SharedString::from(format!("{id}-mixed-sources")))
            .h_flex()
            .items_center()
            .gap(px(4.0))
            .px(px(7.0))
            .py(px(3.0))
            .rounded(px(5.0))
            .border_1()
            .border_color(p.warning_border)
            .bg(p.warning_bg)
            .text_meta()
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.warning_text)
            .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
            .child(action_icon(ActionIconName::Warning, 12.0, p.warning_text))
            .child(summary)
    });

    let loading_badge = opts.loading.then(|| {
        div()
            .id(SharedString::from(format!("{id}-loading")))
            .h_flex()
            .items_center()
            .gap(px(5.0))
            .text_meta()
            .text_color(p.muted)
            .child(action_icon(ActionIconName::Loading, 12.0, p.muted))
            .child(I18n::t(locale, "player-directory", "loading"))
    });

    let expanded =
        window.use_keyed_state(SharedString::from(format!("{id}-options")), cx, |_, _| {
            false
        });
    let show_more = *expanded.read(cx);
    let mut summary = Vec::new();
    if filter.independent_only {
        summary.push(I18n::t(locale, "recurring-mistakes", "independentOnly").to_owned());
    }
    if let Some(db) = filter.database_id {
        summary.push(
            opts.databases
                .iter()
                .find(|d| d.id == db)
                .map_or_else(|| db.to_string(), |d| database_display_name(d, locale)),
        );
    }
    match filter.format {
        MatchFormatFilter::All => {}
        MatchFormatFilter::ExactLength(n) => {
            summary.push(I18n::format_points(locale, i64::from(n)))
        }
        fmt => summary.push(
            I18n::t(
                locale,
                "player-directory",
                if fmt == MatchFormatFilter::Money {
                    "moneyOnly"
                } else {
                    "matchPlayOnly"
                },
            )
            .to_owned(),
        ),
    }
    let toggle =
        crate::ui::action_button::ActionButton::new(SharedString::from(format!("{id}-more")))
            .label(t(locale, "filters"))
            .icon(ActionIconName::Filter)
            .toggle(show_more)
            .palette(p)
            .on_click(move |_, window, cx| {
                expanded.update(cx, |is_open, cx| {
                    *is_open = !*is_open;
                    cx.notify();
                });
                window.refresh();
            });
    let reset = on_change.clone();
    let clear_rival = on_change.clone();
    let clear_since = on_change.clone();
    let on_independent = on_change;
    div()
        .h_flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(12.0))
        .gap_y(px(8.0))
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .child(periods)
        .child(last_n_radios)
        .child(toggle)
        .when(!show_more && !summary.is_empty(), |el| {
            el.child(
                div()
                    .max_w(px(280.))
                    .truncate()
                    .text_meta()
                    .text_color(p.accent)
                    .child(summary.join(" · ")),
            )
        })
        .when(filter.opponent.is_some(), |row| {
            row.child(
                crate::ui::action_button::ActionButton::new(SharedString::from(format!(
                    "{id}-remove-rival"
                )))
                .label(format!("{} ×", t(locale, "headToHead")))
                .palette(p)
                .ghost()
                .on_click(move |_, w, cx| {
                    clear_rival(
                        StatsFilter {
                            opponent: None,
                            ..filter
                        },
                        w,
                        cx,
                    )
                }),
            )
        })
        .when(filter.added_after.is_some(), |row| {
            row.child(
                crate::ui::action_button::ActionButton::new(SharedString::from(format!(
                    "{id}-remove-since"
                )))
                .label(format!("{} ×", t(locale, "sinceSave")))
                .palette(p)
                .ghost()
                .on_click(move |_, w, cx| {
                    clear_since(
                        StatsFilter {
                            added_after: None,
                            ..filter
                        },
                        w,
                        cx,
                    )
                }),
            )
        })
        .when(filter != StatsFilter::default(), |row| {
            row.child(
                crate::ui::action_button::ActionButton::new(SharedString::from(format!(
                    "{id}-reset"
                )))
                .label(t(locale, "resetFilters"))
                .ghost()
                .palette(p)
                .on_click(move |_, w, cx| reset(StatsFilter::default(), w, cx)),
            )
        })
        .when_some(opts.extra_slot, |this, el| this.child(el))
        .when_some(mixed_pill, |this, el| this.child(el))
        .when_some(loading_badge, |this, el| this.child(el))
        .when(show_more, |el| {
            el.child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .w_full()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        Checkbox::new(SharedString::from(format!("{id}-independent")))
                            .label(I18n::t(locale, "recurring-mistakes", "independentOnly"))
                            .checked(filter.independent_only)
                            .on_change(move |&checked, window, cx| {
                                on_independent(
                                    StatsFilter {
                                        independent_only: checked,
                                        ..filter
                                    },
                                    window,
                                    cx,
                                )
                            }),
                    )
                    .when_some(db_select, |this, el| this.child(el))
                    .child(format_radios)
                    .when_some(
                        match filter.format {
                            MatchFormatFilter::ExactLength(n) => Some(n),
                            _ => None,
                        },
                        |row, n| {
                            row.child(
                                div()
                                    .text_label()
                                    .text_color(p.accent)
                                    .child(I18n::format_points(locale, i64::from(n))),
                            )
                        },
                    ),
            )
        })
        .child(info_icon_tooltip(
            SharedString::from(format!("{id}-info")),
            t(locale, "filterHint"),
            p,
        ))
}

/// Compact `(i)` info button that displays `hint` in a native tooltip instead
/// of cluttering cards with multi-line explanatory prose.
pub(super) fn info_icon_tooltip(
    id: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    p: NeonPalette,
) -> impl IntoElement {
    let hint: SharedString = hint.into();
    let tip = hint.clone();
    div()
        .id(id.into())
        .h_flex()
        .items_center()
        .justify_center()
        .w(px(20.0))
        .h(px(20.0))
        .rounded(px(10.0))
        .text_color(p.muted)
        .hover(move |s| s.bg(p.surface_alt).text_color(p.text))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(action_icon(ActionIconName::Help, 13.0, p.muted))
}

/// A titled section card with right-aligned controls in the title bar.
pub(super) fn card_with_header(
    title: impl Into<SharedString>,
    right_controls: impl IntoElement,
    p: NeonPalette,
) -> Div {
    div()
        .v_flex()
        .gap(px(10.0))
        .p(px(14.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .shadow(p.card_shadow())
        .min_w(px(0.0))
        .child(
            div()
                .h_flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_panel()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(title.into()),
                )
                .child(right_controls),
        )
}

/// Stretched equal-width KPI tile (`flex_1().min_w(120px)`).
pub(super) fn figure(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    color: Hsla,
    p: NeonPalette,
) -> Div {
    div()
        .v_flex()
        .flex_1()
        .gap(px(2.0))
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(p.border)
        .bg(p.surface_alt)
        .min_w(px(120.0))
        .child(div().text_meta().text_color(p.muted).child(label.into()))
        .child(
            div()
                .text_subject()
                .font_weight(FontWeight::SEMIBOLD)
                .tabular_nums()
                .text_color(color)
                .child(value.into()),
        )
}

/// Stretched equal-width KPI tile with a muted secondary sub-line.
pub(super) fn figure_with_subtext(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    subtext: Option<SharedString>,
    color: Hsla,
    p: NeonPalette,
) -> Div {
    figure(label, value, color, p).when_some(subtext, |this, sub| {
        this.child(
            div()
                .text_meta()
                .tabular_nums()
                .text_color(p.muted)
                .child(sub),
        )
    })
}

/// Signed semantic delta pill shown inside [`dual_figure`].
#[derive(Debug, Clone)]
pub(super) struct DualFigureDelta {
    pub text: SharedString,
    /// `true` renders in `success_text`/`success_bg`; `false` renders in `bad_text`/`bad_bg`.
    pub favorable: bool,
}

/// Stretched KPI tile comparing Player (`text_subject`, `p.text`) against
/// muted `"vs Opp"` context (`text_meta`, `p.muted`) and an optional signed
/// semantic delta pill.
pub(super) fn dual_figure(
    label: impl Into<SharedString>,
    player_value: impl Into<SharedString>,
    opponent_value: Option<SharedString>,
    delta: Option<DualFigureDelta>,
    p: NeonPalette,
) -> Div {
    let pill = delta.map(|d| {
        let (fg, bg, border) = if d.favorable {
            (p.success_text, p.success_bg, p.success_border)
        } else {
            (p.bad_text, p.bad_bg, p.bad_border)
        };
        div()
            .px(px(5.0))
            .py(px(1.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_meta()
            .font_weight(FontWeight::SEMIBOLD)
            .tabular_nums()
            .text_color(fg)
            .child(d.text)
    });

    div()
        .v_flex()
        .flex_1()
        .gap(px(3.0))
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(p.border)
        .bg(p.surface_alt)
        .min_w(px(140.0))
        .child(div().text_meta().text_color(p.muted).child(label.into()))
        .child(
            div()
                .h_flex()
                .flex_wrap()
                .items_baseline()
                .gap(px(6.0))
                .child(
                    div()
                        .text_subject()
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(p.text)
                        .child(player_value.into()),
                )
                .when_some(opponent_value, |this, opp| {
                    this.child(
                        div()
                            .text_meta()
                            .tabular_nums()
                            .text_color(p.muted)
                            .child(format!("vs {opp}")),
                    )
                })
                .when_some(pill, |this, el| this.child(el)),
        )
}

/// Unified `8×8` chart legend glyph with muted label.
pub(super) fn legend_dot(
    label: impl Into<SharedString>,
    color: Hsla,
    p: NeonPalette,
) -> impl IntoElement {
    div()
        .h_flex()
        .items_center()
        .gap(px(5.0))
        .child(div().w(px(8.0)).h(px(8.0)).rounded(px(2.0)).bg(color))
        .child(div().text_meta().text_color(p.muted).child(label.into()))
}

/// A muted one-line note.
pub(super) fn note(text: impl Into<SharedString>, p: NeonPalette) -> impl IntoElement {
    div().text_meta().text_color(p.muted).child(text.into())
}

/// A loss rate on the PR scale, or a dash.
pub(super) fn rate_text(locale: Locale, rate: Option<f64>) -> String {
    rate.map_or_else(|| "—".to_owned(), |value| format_pr(locale, value))
}

/// A rating impact with its sign; positive values cost rating.
pub(super) fn impact_text(locale: Locale, impact: Option<f64>) -> String {
    impact.map_or_else(
        || "—".to_owned(),
        |value| format_signed_decimal(locale, value, 2, 2),
    )
}

pub(super) fn category_label(locale: Locale, category: InsightCategory) -> &'static str {
    match category {
        InsightCategory::Doubling => t(locale, "doubling"),
        InsightCategory::Taking => t(locale, "taking"),
        _ => category.game_plan().map_or("", |plan| {
            crate::workspaces::positions::game_plan_label(locale, plan)
        }),
    }
}

pub(super) fn theme_label(locale: Locale, theme: CheckerTheme) -> &'static str {
    crate::review::checker_theme_label(locale, theme)
}

pub(super) fn note_label(locale: Locale, note: CoachNote) -> &'static str {
    crate::review::coach_note_label(locale, note)
}

/// What a coach's note advises.
pub(super) fn note_advice(locale: Locale, note: CoachNote) -> &'static str {
    crate::review::coach_note_advice(locale, note)
}

pub(super) fn cube_kind_label(locale: Locale, kind: MistakeKind) -> &'static str {
    crate::workspaces::positions::mistake_kind_label(locale, kind)
}

pub(super) fn score_situation_label(locale: Locale, situation: ScoreSituation) -> &'static str {
    crate::review::score_situation_label(locale, situation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periods_count_back_from_today() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 31).unwrap();
        assert_eq!(
            StatsPeriod::Year.since(today),
            NaiveDate::from_ymd_opt(2025, 3, 31)
        );
        assert_eq!(
            StatsPeriod::Quarter.since(today),
            NaiveDate::from_ymd_opt(2025, 12, 31)
        );
        assert_eq!(
            StatsPeriod::Month.since(today),
            NaiveDate::from_ymd_opt(2026, 3, 1)
        );
        assert_eq!(StatsFilter::default().since(), None);
    }

    #[test]
    fn stats_filter_roundtrips_query_and_prefs() {
        let db_id = Uuid::new_v4();
        let filter = StatsFilter {
            rating_profile: Some(Uuid::new_v4()),
            period: Some(StatsPeriod::Quarter),
            independent_only: true,
            database_id: Some(db_id),
            format: MatchFormatFilter::MatchPlay,
            last_n_matches: Some(25),
            opponent: None,
            added_after: None,
        };
        let query = filter.query(InsightPlayer::Profile(Uuid::new_v4()));
        assert_eq!(query.rating_profile, filter.rating_profile);
        assert!(query.independent_only);
        assert_eq!(query.database_id, Some(db_id));
        assert_eq!(query.format, MatchFormatFilter::MatchPlay);
        assert_eq!(query.last_n_matches, Some(25));

        let mut prefs = PlayersUiPrefs::default();
        filter.write_to_prefs(&mut prefs);
        assert_eq!(StatsFilter::from_prefs(&prefs), filter);
    }

    #[test]
    fn error_groups_rank_by_loss_or_by_impact_with_unknown_impact_last() {
        let ranked = |mode: RankingMode| {
            let mut rows = [
                ("a", 1.0, None),
                ("b", 3.0, Some(-0.5)),
                ("c", 2.0, Some(0.5)),
                ("d", 2.0, None),
            ];
            mode.sort_errors(&mut rows, |row| (row.1, row.2));
            rows.map(|row| row.0)
        };
        assert_eq!(ranked(RankingMode::Absolute), ["b", "c", "d", "a"]);
        assert_eq!(ranked(RankingMode::Rate), ["b", "c", "d", "a"]);
        assert_eq!(ranked(RankingMode::Impact), ["c", "b", "a", "d"]);
    }

    #[test]
    fn databases_are_replaced_only_when_the_filter_bar_changes() {
        use crate::workspaces::scope_picker::test_database;
        let first = test_database("First");
        let mut current = vec![first.clone()];
        let mut counted = first.clone();
        counted.match_count += 1;
        assert!(!replace_databases(&mut current, vec![counted.clone()]));
        assert_eq!(current[0].match_count, first.match_count);
        counted.name = "Renamed".into();
        assert!(replace_databases(&mut current, vec![counted]));
        assert_eq!(current[0].name, "Renamed");
        assert!(replace_databases(
            &mut current,
            vec![first, test_database("Second")]
        ));
        assert!(replace_databases(&mut current, Vec::new()));
        assert!(current.is_empty());
    }

    #[test]
    fn bearoff_theme_label_is_localized() {
        assert_eq!(theme_label(Locale::En, CheckerTheme::Bearoff), "Bearoff");
        assert_eq!(theme_label(Locale::De, CheckerTheme::Bearoff), "Auswürfeln");
    }
}
