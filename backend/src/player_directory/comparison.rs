use super::{PlayerRating, PlayerRatingPoint, RatingTotals};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[derive(Default)]
pub struct RatingComparison {
    pub match_ids: Vec<Uuid>,
    pub ratings: BTreeMap<String, PlayerRating>,
    /// Shared sides without a complete, aligned decision history.
    pub skipped_sides: usize,
}

/// A virtual player may represent both opponents. Intersect sides first in
/// both comparison modes and keep each match's contributions together.
pub(super) fn shared_sides<'a>(
    history: impl IntoIterator<Item = &'a PlayerRatingPoint>,
    profiles: &BTreeSet<String>,
) -> impl Iterator<Item = (Uuid, Vec<&'a PlayerRatingPoint>)> {
    let mut sides = BTreeMap::new();
    for point in history {
        if profiles.len() >= 2 && profiles.contains(&point.profile) {
            sides
                .entry((point.match_id, point.contribution.side))
                .or_insert_with(BTreeMap::new)
                .insert(point.profile.as_str(), point);
        }
    }

    let required = profiles.len();
    sides
        .into_iter()
        .filter(move |(_, points)| points.len() == required)
        .map(|((id, _), points)| (id, points.into_values().collect()))
}

#[derive(Default)]
pub(super) struct GroupTotals<'a> {
    pub match_ids: Vec<Uuid>,
    pub totals: BTreeMap<&'a str, RatingTotals>,
    pub skipped_sides: usize,
}

impl GroupTotals<'_> {
    pub fn finish(mut self) -> RatingComparison {
        self.match_ids.dedup();
        let ratings = self
            .totals
            .into_iter()
            .filter_map(|(profile, total)| {
                Some((profile.to_owned(), total.rating(profile.to_owned())?))
            })
            .collect();
        RatingComparison {
            match_ids: self.match_ids,
            ratings,
            skipped_sides: self.skipped_sides,
        }
    }
}

pub fn compare_ratings<'a>(
    history: impl IntoIterator<Item = &'a PlayerRatingPoint>,
    profiles: &BTreeSet<String>,
) -> RatingComparison {
    let mut group = GroupTotals::default();
    for (id, points) in shared_sides(history, profiles) {
        group.match_ids.push(id);
        for point in points {
            group
                .totals
                .entry(&point.profile)
                .or_default()
                .include(point);
        }
    }
    group.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player_directory::RatingContribution;
    use chrono::NaiveDate;

    fn point(id: u128, side: i16, profile: &str, decisions: i64, loss: f64) -> PlayerRatingPoint {
        PlayerRatingPoint {
            match_id: Uuid::from_u128(id),
            date: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap().into(),
            profile: profile.to_owned(),
            decisions,
            value: 500.0 * loss / decisions as f64,
            checker_value: None,
            cube_value: None,
            contribution: RatingContribution {
                side,
                loss,
                ..Default::default()
            },
        }
    }

    #[test]
    fn comparison_group_intersects_sides_and_weights_each_profile_separately() {
        let mut a = point(1, 0, "A", 10, 0.6);
        a.contribution.checker_decisions = 8;
        a.contribution.checker_loss = Some(0.4);
        let history = [
            a,
            point(1, 0, "B", 3, 0.3),
            point(1, 1, "A", 2, 0.1),
            point(1, 1, "B", 2, 0.2),
            point(2, 0, "A", 1, 0.8),
            point(2, 1, "B", 1, 0.9),
            point(3, 0, "B", 15, 0.3),
            point(3, 0, "A", 8, 0.3),
            point(4, 0, "A", 45, 1.0),
            point(4, 0, "C", 5, 0.5),
        ];
        let group = compare_ratings(&history, &BTreeSet::from(["A".into(), "B".into()]));
        assert_eq!(group.match_ids, [Uuid::from_u128(1), Uuid::from_u128(3)]);
        let a = &group.ratings["A"];
        assert_eq!((a.match_count, a.decisions, a.value), (2, 20, 25.0));
        assert_eq!(a.checker_value, Some(25.0));
        assert!((a.cube_value.unwrap() - 50.0).abs() < 1e-10);
        let b = &group.ratings["B"];
        assert_eq!((b.value, b.checker_value, b.cube_value), (20.0, None, None));
        let subset = compare_ratings(&history, &BTreeSet::from(["A".into(), "C".into()]));
        assert_eq!(subset.match_ids, [Uuid::from_u128(4)]);
        for profiles in [vec![], vec!["A"], vec!["A", "B", "C"]] {
            let group =
                compare_ratings(&history, &profiles.into_iter().map(String::from).collect());
            assert!(group.match_ids.is_empty() && group.ratings.is_empty());
        }
    }
}
