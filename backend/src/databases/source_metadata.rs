use super::*;

#[derive(Debug)]
pub struct SourceMetadata {
    pub played_on: Option<NaiveDate>,
    pub tournament: Option<String>,
    pub round: Option<String>,
    pub place: Option<String>,
    pub result_state: String,
    pub white_score: Option<i32>,
    pub black_score: Option<i32>,
}

/// Only explicit SGF properties are trusted. A game RE alone is not a match result.
/// Only tests call this; those in `tests/native` need it public.
pub fn source_metadata(sgf: &str) -> SourceMetadata {
    let trees = crate::import::sgf::parse_trees(sgf).unwrap_or_default();
    metadata_from_trees(&trees)
}

pub(crate) fn metadata_from_trees(trees: &[Vec<crate::import::sgf::Node>]) -> SourceMetadata {
    let mut out = SourceMetadata {
        played_on: None,
        tournament: None,
        round: None,
        place: None,
        result_state: "unknown".into(),
        white_score: None,
        black_score: None,
    };
    let Some(first) = trees.first().and_then(|t| t.first()) else {
        return out;
    };
    let prop = |key: &str, limit: usize| {
        first
            .get(key)
            .and_then(|v| v.first())
            .filter(|v| !v.trim().is_empty() && v.chars().count() <= limit)
            .cloned()
    };
    out.played_on = prop("DT", 10)
        .filter(|v| v.len() == 10)
        .and_then(|v| NaiveDate::parse_from_str(&v, "%Y-%m-%d").ok());
    out.tournament = prop("EV", 240);
    out.round = prop("RO", 120);
    out.place = prop("PC", 240);
    let Some(last) = trees.last().and_then(|t| t.first()) else {
        return out;
    };
    let mi = |key: &str| {
        last.get("MI")
            .and_then(|v| v.iter().find_map(|v| v.strip_prefix(key)))
            .and_then(|v| v.parse::<i32>().ok())
            .filter(|v| *v >= 0)
    };
    let (Some(length), Some(mut white), Some(mut black)) = (mi("length:"), mi("ws:"), mi("bs:"))
    else {
        return out;
    };
    if length == 0 {
        return out;
    }
    if let Some(result) = last.get("RE").and_then(|v| v.first()) {
        let Some((side, points)) = result.split_once('+') else {
            return out;
        };
        let points = points.strip_suffix('R').unwrap_or(points);
        let Ok(points) = points.parse::<i32>() else {
            return out;
        };
        if points <= 0 {
            return out;
        }
        match side {
            "W" => {
                let Some(n) = white.checked_add(points) else {
                    return out;
                };
                white = n
            }
            "B" => {
                let Some(n) = black.checked_add(points) else {
                    return out;
                };
                black = n
            }
            _ => return out,
        }
    }
    if prop("AP", 32).as_deref() == Some(crate::import::ogxm::SGF_APPLICATION) {
        // OGXM §5.4.6 caps the match score at the target, even if the
        // final game's award was larger than the remaining points.
        white = white.min(length);
        black = black.min(length);
    }
    if white < length && black < length {
        // A NeonDojo forfeit awards the remaining match points without a game result.
        match prop(crate::import::sgf::MATCH_FORFEIT_PROPERTY, 1).as_deref() {
            Some("W") => black = length,
            Some("B") => white = length,
            _ => {}
        }
    }
    out.white_score = Some(white);
    out.black_score = Some(black);
    out.result_state = if white >= length || black >= length {
        "completed"
    } else {
        "ongoing"
    }
    .into();
    out
}
