//! A linked XG folder augments the profile comparison only. It never
//! imports matches or overrides a match's selected local analysis.
use super::{
    AppState, DomainError, PlayerRating, PlayerRatingPoint, RatingContribution, RatingTotals,
    performance_rating_value,
};
use crate::{
    databases::MatchDate,
    import::{XgMatchRating, read_xg_rating},
    match_analysis::xg::{PROFILE_PREFIX, multiplier},
    sqlite_store::codec::{Id, Ids},
};
use std::{collections::BTreeMap, path::PathBuf};
use uuid::Uuid;

const PROFILE: &str = "XG · 3-ply (.xg)";

#[derive(Default)]
pub struct XgReference {
    pub rating: Option<PlayerRating>,
    pub points: Vec<PlayerRatingPoint>,
    /// Counted 2- and 3-ply cube decisions for this profile across linked matches.
    pub cube_depths: [i64; 2],
    pub skipped: usize,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Identity {
    replay: Vec<u8>,
    length: i32,
    names: [String; 2],
}

impl Identity {
    // The fingerprint is relative to the roller. Canonicalize names and
    // carry the orientation separately so either file can have White first.
    fn new(replay: Vec<u8>, length: i32, names: [String; 2]) -> Option<(Self, bool)> {
        let mut names = names.map(|s| s.trim().to_lowercase());
        if names[0] == names[1] || names.iter().any(String::is_empty) {
            return None;
        }
        let reversed = names[0] > names[1];
        if reversed {
            names.swap(0, 1);
        }
        Some((
            Self {
                replay,
                length,
                names,
            },
            reversed,
        ))
    }
}

type History = BTreeMap<(Uuid, i16), MatchDate>;
type Matches = BTreeMap<Identity, Vec<(Uuid, bool)>>;

pub(crate) async fn xg_reference(
    state: &AppState,
    folder: PathBuf,
    history: &[PlayerRatingPoint],
) -> Result<XgReference, DomainError> {
    // Inherit eligibility, player aliases and the selected PR method from
    // the local history. A side can have many analysis profiles.
    let sides: History = history
        .iter()
        .filter(|p| p.profile.starts_with(PROFILE_PREFIX))
        .map(|p| ((p.match_id, p.contribution.side), p.date))
        .collect();
    if sides.is_empty() {
        return Ok(XgReference::default());
    }
    let ids: Vec<_> = sides.keys().map(|k| k.0).collect();
    let matches = state
        .library()
        .read(move |db| {
            let mut matches = Matches::new();
            let mut stmt = db.prepare(
                "SELECT id, white, black, match_length, played_record_fingerprint
            FROM matches WHERE id IN (SELECT unhex(value) FROM json_each(?1))
            AND played_record_fingerprint IS NOT NULL AND NOT collection_only",
            )?;
            let mut rows = stmt.query([Ids(&ids)])?;
            while let Some(row) = rows.next()? {
                if let Some((key, reversed)) =
                    Identity::new(row.get(4)?, row.get(3)?, [row.get(1)?, row.get(2)?])
                {
                    matches
                        .entry(key)
                        .or_default()
                        .push((row.get::<_, Id>(0)?.0, reversed));
                }
            }
            Ok::<_, DomainError>(matches)
        })
        .await?;
    // File access and decompression must not hold a library reader.
    tokio::task::spawn_blocking(move || load(folder, matches, sides))
        .await
        .map_err(anyhow::Error::from)?
}

fn load(folder: PathBuf, matches: Matches, sides: History) -> Result<XgReference, DomainError> {
    let entries = std::fs::read_dir(folder).map_err(anyhow::Error::from)?;
    let analyses = entries.filter_map(|entry| {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => return Some(Err(error.into())),
        };
        let path = entry.path();
        if !path.extension()?.eq_ignore_ascii_case("xg")
            || !entry.file_type().is_ok_and(|t| t.is_file())
        {
            return None;
        }
        Some(read_xg_rating(&path))
    });
    Ok(resolve(analyses, matches, sides))
}

fn resolve(
    analyses: impl IntoIterator<Item = anyhow::Result<XgMatchRating>>,
    matches: Matches,
    sides: History,
) -> XgReference {
    let mut files = BTreeMap::new();
    let mut skipped = 0;
    for analysis in analyses {
        let Ok(mut rating) = analysis else {
            skipped += 1;
            continue;
        };
        let Some((key, reversed)) = Identity::new(
            std::mem::take(&mut rating.fingerprint),
            rating.length,
            std::mem::take(&mut rating.players),
        ) else {
            skipped += 1;
            continue;
        };
        if !matches.contains_key(&key) {
            continue;
        }
        if reversed {
            rating.sides.swap(0, 1);
        }
        // Never let directory order choose between conflicting analyses.
        use std::collections::btree_map::Entry;
        match files.entry(key) {
            Entry::Vacant(slot) => {
                slot.insert(Some(rating));
            }
            Entry::Occupied(mut slot) => {
                if slot.get().as_ref() != Some(&rating) {
                    skipped += 1 + usize::from(slot.get().is_some());
                    slot.insert(None);
                }
            }
        }
    }
    let mut reference = XgReference {
        skipped,
        ..Default::default()
    };
    let mut total = RatingTotals::default();
    for (key, file) in files {
        let Some(file) = file else {
            continue;
        };
        for &(id, reversed) in &matches[&key] {
            for side in [0_i16, 1] {
                let Some(&date) = sides.get(&(id, side)) else {
                    continue;
                };
                if let Some((point, depths)) = point(&file, id, date, side, reversed) {
                    total.include(&point);
                    reference.points.push(point);
                    for (n, count) in reference.cube_depths.iter_mut().zip(depths) {
                        *n += count;
                    }
                }
            }
        }
    }
    reference.rating = total.rating(PROFILE.to_owned());
    reference
}

fn point(
    file: &XgMatchRating,
    match_id: Uuid,
    date: MatchDate,
    side: i16,
    reversed: bool,
) -> Option<(PlayerRatingPoint, [i64; 2])> {
    let s = &file.sides[(side as usize) ^ usize::from(reversed)];
    let factor = multiplier(file.length);
    let loss = (s.checker_loss + s.cube_loss) * factor;
    let cubes = s.cube_depths.iter().sum::<i64>();
    let decisions = s.checker + cubes;
    Some((
        PlayerRatingPoint {
            match_id,
            date,
            profile: PROFILE.to_owned(),
            decisions,
            value: performance_rating_value(loss, decisions)?,
            checker_value: performance_rating_value(s.checker_loss * factor, s.checker),
            cube_value: performance_rating_value(s.cube_loss * factor, cubes),
            contribution: RatingContribution {
                side,
                loss,
                checker_loss: Some(s.checker_loss * factor),
                checker_decisions: s.checker,
                source: Some(super::DecisionSource::Linked(s.decisions.as_slice().into())),
                multiplier: factor,
            },
        },
        s.cube_depths,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(loss: f64) -> anyhow::Result<XgMatchRating> {
        let mut rating = XgMatchRating {
            players: [" Zoe ".into(), "Anna".into()],
            fingerprint: vec![1],
            length: 1,
            sides: Default::default(),
        };
        rating.sides[0].checker = 3;
        rating.sides[0].checker_loss = loss;
        rating.sides[1].checker = 5;
        Ok(rating)
    }

    #[test]
    fn xg_reference_reversed_sides_and_copies_do_not_inflate_ratings() {
        let id = Uuid::nil();
        let date = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap().into();
        let sides = History::from([((id, 1), date)]);
        let (key, reverse) = Identity::new(vec![1], 1, ["Anna".into(), "zoe".into()]).unwrap();
        let matches = Matches::from([(key, vec![(id, reverse)])]);
        let result = resolve([file(0.125), file(0.125)], matches.clone(), sides.clone());
        let rating = result.rating.unwrap();
        assert_eq!(rating.decisions, 3);
        assert_eq!(rating.value, 31.25);
        assert_eq!(rating.cube_value, None);
        assert_eq!(result.points[0].contribution.side, 1);
        assert_eq!(result.points.len(), 1);
        let conflict = resolve([file(0.125), file(0.33)], matches.clone(), sides.clone());
        assert_eq!(conflict.skipped, 2);
        assert!(conflict.points.is_empty());
        let mut other = file(0.125).unwrap();
        other.fingerprint = vec![2];
        assert!(resolve([Ok(other)], matches, sides).rating.is_none());
        assert!(Identity::new(vec![1], 1, ["A".into(), "a".into()]).is_none());
    }
}
