//! Shared pieces of the player Stats and Insights tabs: the period and
//! learning-aid filters, localized labels and the card frame.

use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::filter_radios;
use chrono::{Days, Local, Months, NaiveDate};
use gpui_kit::{
    App, Div, FontWeight, IntoElement, ParentElement, SharedString, Styled, Window,
    base::StyledExt,
    component::{checkbox::Checkbox, radio::RadioGroup},
    div, px,
};
use neondojo::checker_themes::{CheckerTheme, CoachNote};
use neondojo::player_insights::{InsightCategory, InsightPlayer, PlayerStatsQuery};
use neondojo::recurring_mistakes::MistakeKind;
use neondojo_i18n::{I18n, Locale, format_pr, format_signed_decimal};

use super::summary::PlayerSelection;
use crate::events::WorkspaceEvent;
use uuid::Uuid;

/// What the Stats and Insights tabs ask of the Players workspace.
#[derive(Debug, Clone)]
pub(super) enum PlayerDetailEvent {
    /// Select another player profile.
    OpenPlayer(Uuid),
    /// Open a decision in Analysis.
    Workspace(Box<WorkspaceEvent>),
    /// Keep the other tab on the same filters.
    FilterChanged(StatsFilter),
}

/// Catalog group of the Stats and Insights strings.
pub(super) const GROUP: &str = "player-insights";

pub(super) fn t(locale: Locale, key: &'static str) -> &'static str {
    I18n::t(locale, GROUP, key)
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

    fn key(self) -> &'static str {
        match self {
            Self::Year => "periodYear",
            Self::Quarter => "periodQuarter",
            Self::Month => "periodMonth",
        }
    }
}

/// The filters both tabs share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct StatsFilter {
    pub period: Option<StatsPeriod>,
    pub independent_only: bool,
}

impl StatsFilter {
    pub fn since(self) -> Option<NaiveDate> {
        self.period
            .and_then(|period| period.since(Local::now().date_naive()))
    }

    pub fn query(self, player: InsightPlayer) -> PlayerStatsQuery {
        PlayerStatsQuery {
            player,
            since: self.since(),
            independent_only: self.independent_only,
        }
    }
}

/// Period radios and the learning-aid checkbox.
pub(super) fn filter_bar(
    id: &'static str,
    filter: StatsFilter,
    locale: Locale,
    p: NeonPalette,
    on_change: impl Fn(StatsFilter, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let on_period = on_change.clone();
    let periods: RadioGroup = filter_radios(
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
    div()
        .h_flex()
        .flex_wrap()
        .items_center()
        .gap(px(16.0))
        .child(periods)
        .child(
            Checkbox::new(SharedString::from(format!("{id}-independent")))
                .label(I18n::t(locale, "recurring-mistakes", "independentOnly"))
                .checked(filter.independent_only)
                .on_change(move |&checked, window, cx| {
                    on_change(
                        StatsFilter {
                            independent_only: checked,
                            ..filter
                        },
                        window,
                        cx,
                    )
                }),
        )
        .child(
            div()
                .text_meta()
                .text_color(p.muted)
                .child(t(locale, "filterHint")),
        )
}

/// A titled section card.
pub(super) fn card(title: impl Into<SharedString>, p: NeonPalette) -> Div {
    div()
        .v_flex()
        .gap(px(10.0))
        .p(px(14.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .min_w(px(0.0))
        .child(
            div()
                .text_panel()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(title.into()),
        )
}

/// A small label and value pair.
pub(super) fn figure(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    color: gpui_kit::Hsla,
    p: NeonPalette,
) -> impl IntoElement {
    div()
        .v_flex()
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
                .tabular_nums()
                .text_color(color)
                .child(value.into()),
        )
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
    t(
        locale,
        match theme {
            CheckerTheme::Hitting => "themeHitting",
            CheckerTheme::MakingPoints => "themeMakingPoints",
            CheckerTheme::BackCheckers => "themeBackCheckers",
            CheckerTheme::Safety => "themeSafety",
            CheckerTheme::Flexibility => "themeFlexibility",
            CheckerTheme::Race => "themeRace",
            CheckerTheme::Other => "themeOther",
        },
    )
}

pub(super) fn note_label(locale: Locale, note: CoachNote) -> &'static str {
    t(
        locale,
        match note {
            CoachNote::MissedHit => "noteMissedHit",
            CoachNote::MissedLooseHit => "noteMissedLooseHit",
            CoachNote::NeedlessHit => "noteNeedlessHit",
            CoachNote::MissedPoint => "noteMissedPoint",
            CoachNote::TooBold => "noteTooBold",
            CoachNote::TooSafe => "noteTooSafe",
            CoachNote::RanTooSoon => "noteRanTooSoon",
            CoachNote::StayedBack => "noteStayedBack",
            CoachNote::BrokeAnchor => "noteBrokeAnchor",
            CoachNote::Stacking => "noteStacking",
            CoachNote::MissedPrime => "noteMissedPrime",
        },
    )
}

/// What a coach's note advises.
pub(super) fn note_advice(locale: Locale, note: CoachNote) -> &'static str {
    t(
        locale,
        match note {
            CoachNote::MissedHit => "adviceMissedHit",
            CoachNote::MissedLooseHit => "adviceMissedLooseHit",
            CoachNote::NeedlessHit => "adviceNeedlessHit",
            CoachNote::MissedPoint => "adviceMissedPoint",
            CoachNote::TooBold => "adviceTooBold",
            CoachNote::TooSafe => "adviceTooSafe",
            CoachNote::RanTooSoon => "adviceRanTooSoon",
            CoachNote::StayedBack => "adviceStayedBack",
            CoachNote::BrokeAnchor => "adviceBrokeAnchor",
            CoachNote::Stacking => "adviceStacking",
            CoachNote::MissedPrime => "adviceMissedPrime",
        },
    )
}

pub(super) fn cube_kind_label(locale: Locale, kind: MistakeKind) -> &'static str {
    crate::workspaces::positions::mistake_kind_label(locale, kind)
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
}
