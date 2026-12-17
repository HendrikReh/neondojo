//! An opt-in comparison of the exact same XG-style decisions. Read only the
//! jobs selected by the profile history, including when a newer job arrives.
use super::{
    PlayerRating, PlayerRatingPoint, RatingComparison, RatingContribution,
    comparison::{GroupTotals, shared_sides},
};
use crate::{
    match_analysis::{
        Decision,
        xg::{Action, PROFILE_PREFIX, RatedDecision, classify},
    },
    sqlite_store::codec::{Id, Ids},
};
use rusqlite::Connection;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use uuid::Uuid;

#[derive(Clone, Debug)]
pub(super) enum DecisionSource {
    Local { job: Uuid, expected: u64 },
    Linked(Arc<[RatedDecision]>),
}

impl PlayerRating {
    pub fn is_xg_style(&self) -> bool {
        self.profile.starts_with(PROFILE_PREFIX)
    }
}

/// Captures the selected, fully rated sides before leaving the UI thread.
pub struct CommonDecisions {
    sides: Vec<(Uuid, Vec<PlayerRatingPoint>)>,
}

type Histories = BTreeMap<(Uuid, i16), Vec<RatedDecision>>;

impl CommonDecisions {
    pub fn new<'a>(
        history: impl IntoIterator<Item = &'a PlayerRatingPoint>,
        profiles: &BTreeSet<String>,
    ) -> Self {
        let sides = shared_sides(history, profiles)
            .map(|(id, points)| (id, points.into_iter().cloned().collect()))
            .collect();
        Self { sides }
    }

    pub(crate) fn calculate(self, db: &Connection) -> rusqlite::Result<RatingComparison> {
        let histories = self.load(db)?;
        let mut group = GroupTotals::default();
        for (id, points) in &self.sides {
            let Some(rows) = points
                .iter()
                .map(|p| history(p, &histories))
                .collect::<Option<Vec<_>>>()
            else {
                group.skipped_sides += 1;
                continue;
            };
            let Some(common) = intersect(&rows) else {
                group.skipped_sides += 1;
                continue;
            };
            if common.is_empty() {
                continue;
            }
            group.match_ids.push(*id);
            for (p, decisions) in points.iter().zip(rows) {
                let mut contribution = RatingContribution::default();
                let mut checker = 0.;
                for &i in &common {
                    let d = decisions[i];
                    let loss = d.loss.unwrap_or_default() * p.contribution.multiplier;
                    contribution.loss += loss;
                    if d.action == Action::Checker {
                        contribution.checker_decisions += 1;
                        checker += loss;
                    }
                }
                contribution.checker_loss = Some(checker);
                group.totals.entry(&p.profile).or_default().add(
                    *id,
                    common.len() as i64,
                    &contribution,
                );
            }
        }
        Ok(group.finish())
    }

    fn load(&self, db: &Connection) -> rusqlite::Result<Histories> {
        let mut histories = Histories::new();
        for (_, points) in &self.sides {
            for p in points {
                if let Some(DecisionSource::Local { job, .. }) = p.contribution.source {
                    histories.entry((job, p.contribution.side)).or_default();
                }
            }
        }
        if histories.is_empty() {
            return Ok(histories);
        }
        let mut ids: Vec<_> = histories.keys().map(|key| key.0).collect();
        ids.dedup();
        let mut stmt = db.prepare(
            "SELECT job_id, player, game_no, decision_no, data
            FROM move_analyses WHERE job_id IN (SELECT unhex(value) FROM json_each(?1))
            ORDER BY job_id, game_no, decision_no",
        )?;
        let mut rows = stmt.query([Ids(&ids)])?;
        while let Some(row) = rows.next()? {
            let side: i16 = row.get(1)?;
            let Some(decisions) = histories.get_mut(&(row.get::<_, Id>(0)?.0, side)) else {
                continue;
            };
            // Missing or malformed data leaves the side short of its saved coverage.
            let Ok(d) = serde_json::from_slice::<Decision>(row.get_ref(4)?.as_bytes()?) else {
                continue;
            };
            if d.player != i32::from(side) || d.decision_no != row.get::<_, i32>(3)? {
                continue;
            }
            if let Some((action, counted)) = classify(&d) {
                decisions.push(RatedDecision {
                    game: row.get(2)?,
                    number: d.decision_no,
                    action,
                    loss: counted.then_some(d.equity_loss),
                });
            }
        }
        Ok(histories)
    }
}

fn history<'a>(p: &'a PlayerRatingPoint, histories: &'a Histories) -> Option<&'a [RatedDecision]> {
    let rows: &[RatedDecision] = match p.contribution.source.as_ref()? {
        DecisionSource::Linked(rows) => rows,
        DecisionSource::Local { job, expected } => {
            let rows = histories.get(&(*job, p.contribution.side))?;
            if !p.profile.starts_with(PROFILE_PREFIX) || rows.len() as u64 != *expected {
                return None;
            }
            rows
        }
    };
    let counted = rows.iter().filter(|d| d.loss.is_some());
    let checker = counted
        .clone()
        .filter(|d| d.action == Action::Checker)
        .count() as i64;
    (checker == p.contribution.checker_decisions && counted.count() as i64 == p.decisions)
        .then_some(rows)
}

// A mismatched sequence is an incomplete comparison, even if the totals agree.
fn intersect(rows: &[&[RatedDecision]]) -> Option<Vec<usize>> {
    let first = rows.first()?;
    if rows.iter().any(|r| r.len() != first.len()) {
        return None;
    }
    let mut common = Vec::new();
    for (i, d) in first.iter().enumerate() {
        let key = |r: &RatedDecision| (r.game, r.number, r.action);
        if rows.iter().any(|r| key(&r[i]) != key(d)) {
            return None;
        }
        if rows.iter().all(|r| r[i].loss.is_some()) {
            common.push(i);
        }
    }
    Some(common)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::Candidate,
        match_analysis::{decision, evaluated_cube_decision},
        sqlite_store::codec::Json,
    };

    #[test]
    fn common_decisions_filter_losses_before_weighting_and_reject_missing_rows()
    -> anyhow::Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch("CREATE TABLE move_analyses(job_id BLOB, player INTEGER,game_no INTEGER,decision_no INTEGER,data TEXT)")?;
        let job = Uuid::new_v4();
        let checker = |loss: f64| {
            let mut d = decision(0, "checker", "6/4", "8/6", Some((0., loss)));
            d.checker_candidates.push(Candidate {
                rank: 1,
                notation: "8/6".into(),
                path: None,
                equity: loss,
                probabilities: vec![],
                plies: Some(3),
            });
            d
        };
        let reply = evaluated_cube_decision(0, "take", 0.9, 1., 1.)?;
        for (number, mut d) in [
            (1, checker(0.0004)),
            (3, checker(0.3)),
            (5, checker(0.04)),
            (7, reply),
        ] {
            d.decision_no = number;
            db.execute(
                "INSERT INTO move_analyses VALUES(?1,0,1,?2,?3)",
                rusqlite::params![Id(job), number, Json(d)],
            )?;
        }
        let mut local = PlayerRatingPoint {
            match_id: Uuid::new_v4(),
            date: chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap().into(),
            profile: format!("{PROFILE_PREFIX}A"),
            decisions: 3,
            value: 0.,
            checker_value: None,
            cube_value: None,
            contribution: RatingContribution {
                source: Some(DecisionSource::Local { job, expected: 4 }),
                checker_decisions: 2,
                multiplier: 1.,
                ..Default::default()
            },
        };
        let mut linked = local.clone();
        linked.profile = "XG".into();
        let linked_rows =
            [(1, Some(0.2)), (3, None), (5, Some(0.08)), (7, Some(0.02))].map(|(number, loss)| {
                RatedDecision {
                    game: 1,
                    number,
                    action: if number == 7 {
                        Action::Take
                    } else {
                        Action::Checker
                    },
                    loss,
                }
            });
        linked.contribution.source = Some(DecisionSource::Linked(linked_rows.into()));
        let names = BTreeSet::from([local.profile.clone(), linked.profile.clone()]);
        let compare = |a: &PlayerRatingPoint, b: &PlayerRatingPoint| {
            CommonDecisions::new([a, b], &names).calculate(&db)
        };
        let result = compare(&local, &linked)?;
        assert_eq!(result.match_ids, [local.match_id]);
        assert_eq!(result.skipped_sides, 0);
        let a = &result.ratings[&local.profile];
        let b = &result.ratings["XG"];
        assert_eq!((a.decisions, b.decisions), (2, 2));
        assert_eq!(
            (a.value, a.checker_value, a.cube_value),
            (10., Some(20.), Some(0.))
        );
        assert_eq!((b.value, b.checker_value), (25., Some(40.)));
        assert!((b.cube_value.unwrap() - 10.).abs() < 1e-10);
        // A one-point match with an additional shared checker decision.
        // Its multiplier applies only to its own loss before pooling.
        let next = Uuid::new_v4();
        let extra = [&local, &linked].map(|p| {
            let mut p = p.clone();
            p.match_id = next;
            p.decisions = 1;
            p.contribution.checker_decisions = 1;
            p.contribution.multiplier = 1.5;
            p.contribution.source = Some(DecisionSource::Linked(
                [RatedDecision {
                    game: 1,
                    number: 1,
                    action: Action::Checker,
                    loss: Some(0.1),
                }]
                .into(),
            ));
            p
        });
        let group = CommonDecisions::new([&local, &linked].into_iter().chain(&extra), &names)
            .calculate(&db)?;
        assert_eq!(
            (
                group.ratings["XG"].match_count,
                group.ratings["XG"].decisions
            ),
            (2, 3)
        );
        assert!((group.ratings["XG"].value - 500. * 0.25 / 3.).abs() < 1e-10);
        assert!((group.ratings[&local.profile].value - 500. * 0.19 / 3.).abs() < 1e-10);
        local.contribution.side = 1;
        assert!(compare(&local, &linked)?.match_ids.is_empty());
        local.contribution.side = 0;
        db.execute("DELETE FROM move_analyses WHERE decision_no=1", [])?;
        let result = compare(&local, &linked)?;
        assert_eq!(result.skipped_sides, 1);
        assert!(result.ratings.is_empty() && result.match_ids.is_empty());
        Ok(())
    }

    #[test]
    fn intersection_checks_all_profiles_games_and_actions() {
        let d = RatedDecision {
            game: 1,
            number: 1,
            action: Action::Checker,
            loss: Some(0.),
        };
        let second = RatedDecision { game: 2, ..d };
        let a = [d, second];
        let b = [
            d,
            RatedDecision {
                loss: None,
                ..second
            },
        ];
        let c = [RatedDecision { loss: None, ..d }, second];
        assert_eq!(intersect(&[&a, &b]), Some(vec![0]));
        assert_eq!(intersect(&[&a, &b, &c]), Some(vec![]));
        for other in [
            second,
            RatedDecision { number: 3, ..d },
            RatedDecision {
                action: Action::Double,
                ..d
            },
        ] {
            assert_eq!(intersect(&[&[d], &[other]]), None);
        }
        assert_eq!(intersect(&[&a, &[d]]), None);
    }
}
