//! Checker evaluations as delivered by the selected catalog source.
use super::state::CompareEngineSlot;
use neondojo::{
    analysis_catalog::{AnalysisCatalogEntry, SelectedPositionAnalysis},
    engine::Candidate,
    imported_analysis::ImportedCandidate,
    model::Position,
};
use neondojo_i18n::{
    CheckerPositionRef, I18n, Locale, format_decimal, format_equity_digits, format_percent,
    format_ply, localize_decision, localize_decision_in_position,
};
use std::{cmp::Reverse, collections::HashMap};

/// A board preview keeps the exact engine route, even when another route ends on the same board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidatePreview {
    pub route: String,
    pub comparison: Option<(CompareEngineSlot, Option<i32>)>,
}

impl CandidatePreview {
    pub fn move_only(route: String) -> Self {
        Self {
            route,
            comparison: None,
        }
    }

    pub fn caption(&self, locale: Locale) -> String {
        let route = route_label(locale, &self.route);
        match self.comparison {
            Some((slot, Some(rank))) => format!("{} · #{rank} · {route}", slot.label()),
            Some((slot, None)) => format!("{} · {route}", slot.label()),
            None => route,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CheckerCandidate {
    pub rank: i32,
    pub rollout: Option<(uuid::Uuid, u8)>,
    /// Only available when all XG candidates have a finite equity in one known unit.
    pub xg_equity_rank: Option<i32>,
    pub notation: String,
    pub path: Option<String>,
    pub equity: Option<f64>,
    pub unit: String,
    pub depth: Option<String>,
    /// Cumulative win, win gammon+, win BG, loss, lose gammon+, lose BG.
    probabilities: [Option<f64>; 6],
}

const PROBABILITY_KEYS: [&str; 6] = [
    "win",
    "win_gammon",
    "win_backgammon",
    "lose",
    "lose_gammon",
    "lose_backgammon",
];

fn valid_probabilities(mut p: [Option<f64>; 6]) -> [Option<f64>; 6] {
    for value in &mut p {
        *value = value.filter(|v| (0.0..=1.0).contains(v));
    }
    p[3] = p[3].or_else(|| p[0].map(|win| 1.0 - win));
    p
}

impl CheckerCandidate {
    pub fn native(candidate: &Candidate, unit: &str) -> Self {
        Self {
            rank: candidate.rank,
            rollout: None,
            xg_equity_rank: None,
            notation: candidate.notation.clone(),
            path: candidate.path.clone(),
            equity: Some(candidate.equity).filter(|n| n.is_finite()),
            unit: unit.to_owned(),
            depth: candidate
                .plies
                .and_then(|n| u32::try_from(n).ok())
                .map(|n| format_ply(Locale::En, n)),
            probabilities: valid_probabilities(std::array::from_fn(|i| {
                candidate.probabilities.get(i).copied()
            })),
        }
    }

    fn imported(candidate: &ImportedCandidate) -> Self {
        let values = &candidate.probabilities;
        Self {
            rank: candidate.rank,
            rollout: None,
            xg_equity_rank: None,
            notation: candidate.notation.clone(),
            path: None,
            equity: candidate.equity.filter(|n| n.is_finite()),
            unit: candidate.equity_kind.clone(),
            depth: candidate.depth.clone().or_else(|| {
                candidate
                    .depth_plies
                    .and_then(|n| u32::try_from(n).ok())
                    .map(|n| format_ply(Locale::En, n))
            }),
            probabilities: valid_probabilities(std::array::from_fn(|i| {
                values
                    .get(PROBABILITY_KEYS[i])
                    .or_else(|| values.get(i))?
                    .as_f64()
            })),
        }
    }

    pub fn preview(&self) -> &str {
        self.path.as_deref().unwrap_or(&self.notation)
    }

    pub fn comparison_preview(&self, slot: CompareEngineSlot) -> CandidatePreview {
        let rank = match slot {
            CompareEngineSlot::Xg => self.xg_equity_rank,
            _ => Some(self.rank),
        };
        CandidatePreview {
            route: self.preview().to_owned(),
            comparison: Some((slot, rank)),
        }
    }

    pub fn rank(&self) -> i32 {
        self.xg_equity_rank.unwrap_or(self.rank)
    }

    fn comparable_unit(&self) -> Option<&str> {
        match self.unit.as_str() {
            "cubeful" | "normalized_cubeful" => Some("cubeful"),
            "cubeless" => Some("cubeless"),
            "mwc" => Some("mwc"),
            _ => None,
        }
    }

    pub fn unit_label(&self, locale: Locale) -> &'static str {
        match self.unit.as_str() {
            "cubeful" => I18n::t(locale, "candidate", "cubefulUnit"),
            "cubeless" => I18n::t(locale, "candidate", "cubelessUnit"),
            "normalized_cubeful" => I18n::t(locale, "candidate", "normalizedCubeful"),
            "mwc" => "MWC",
            _ => I18n::t(locale, "candidate", "unknownUnit"),
        }
    }

    pub(super) fn delta(&self, reference: &Self) -> Option<f64> {
        if self.comparable_unit()? != reference.comparable_unit()? {
            return None;
        }
        Some(self.equity? - reference.equity?).filter(|v| v.is_finite())
    }

    pub fn loss(&self, best: Option<&Self>) -> Option<f64> {
        let best = best?;
        if self.unit != best.unit {
            return None;
        }
        best.delta(self).filter(|loss| *loss >= 0.0)
    }

    pub fn equity_text(&self, locale: Locale, digits: usize) -> String {
        self.equity.map_or_else(
            || "—".into(),
            |v| match self.unit.as_str() {
                "mwc" => format_percent(locale, v, digits),
                _ => format_equity_digits(locale, v, digits),
            },
        )
    }

    pub fn difference_text(
        &self,
        locale: Locale,
        difference: Option<f64>,
        digits: usize,
        signed: bool,
    ) -> String {
        let Some(v) = difference else {
            return "—".into();
        };
        let mwc = self.unit == "mwc";
        let value = if mwc { v * 100.0 } else { v };
        let number = if signed {
            format_equity_digits(locale, value, digits)
        } else {
            format_decimal(locale, value, digits, digits)
        };
        if mwc {
            I18n::format(
                locale,
                "candidate",
                "percentagePoints",
                &[("value", number.into())],
            )
        } else {
            number
        }
    }

    /// Display the outcome groups as total, gammon only, and backgammon.
    pub fn outcomes(&self) -> [Option<f64>; 6] {
        let mut p = self.probabilities;
        for side in p.as_chunks_mut::<3>().0 {
            let (total, gammon, bg) = (side[0], side[1], side[2]);
            // XG can store a total and its sub-outcomes as float32.
            let exceeds =
                |a: Option<f64>, b: Option<f64>| a.zip(b).is_some_and(|(a, b)| a - b > 1e-7);
            if exceeds(gammon, total) || exceeds(bg, gammon) || exceeds(bg, total) {
                side[1] = None;
                side[2] = None;
            } else {
                side[1] = gammon.zip(bg).map(|(g, b)| (g - b).max(0.0));
            }
        }
        p
    }

    pub fn explanation_chances(&self) -> Option<[f64; 6]> {
        let [w, wg, wb, l, lg, lb] = self.probabilities;
        // The explanation accepts complete cumulative probability vectors.
        self.outcomes()
            .iter()
            .all(Option::is_some)
            .then_some([w?, wg?, wb?, l?, lg?, lb?])
    }
}

fn is_xg_engine(engine: &str) -> bool {
    let engine = engine.to_ascii_lowercase();
    engine
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|w| w == "xg")
        || engine.match_indices("extreme gammon").any(|(i, name)| {
            let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
            !engine[..i].ends_with(word) && !engine[i + name.len()..].starts_with(word)
        })
}

pub fn extract_candidates(
    result: &SelectedPositionAnalysis,
    player: i32,
    slot: Option<CompareEngineSlot>,
) -> Vec<CheckerCandidate> {
    if slot != Some(CompareEngineSlot::Xg) {
        let native = result
            .analysis
            .as_ref()
            .map(|a| &a.candidates)
            .or_else(|| result.decision.as_ref().map(|d| &d.checker_candidates));
        if let Some(candidates) = native
            && !candidates.is_empty()
        {
            let unit = result
                .native_checker_equity_kind
                .map_or("unknown", |unit| unit.as_str());
            return candidates
                .iter()
                .map(|c| CheckerCandidate::native(c, unit))
                .collect();
        }
        if slot.is_some() {
            return vec![];
        }
    }
    let Some(record) = result.records.iter().find(|r| {
        r.data.kind == "checker"
            && r.data.player == player
            && !r.data.candidates.is_empty()
            && (slot.is_none() || is_xg_engine(&r.data.engine))
    }) else {
        return vec![];
    };
    let mut candidates = record
        .data
        .candidates
        .iter()
        .enumerate()
        .map(|(original_slot, candidate)| {
            let mut row = CheckerCandidate::imported(candidate);
            if let Ok(slot) = u8::try_from(original_slot)
                && record.rollout_slots.contains(&slot)
            {
                row.rollout = Some((record.id, slot));
            }
            row
        })
        .collect::<Vec<_>>();
    if (record.source_format == "xg" || slot == Some(CompareEngineSlot::Xg))
        && candidates[0].comparable_unit().is_some()
        && candidates
            .iter()
            .all(|c| c.equity.is_some() && c.unit == candidates[0].unit)
    {
        candidates.sort_by(|a, b| {
            b.equity
                .partial_cmp(&a.equity)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.rank.cmp(&b.rank))
        });
        for (i, candidate) in candidates.iter_mut().enumerate() {
            candidate.xg_equity_rank = Some(i as i32 + 1);
        }
    }
    candidates
}

pub fn comparison_options<'a>(
    entries: &'a [AnalysisCatalogEntry],
    selected: Option<&'a AnalysisCatalogEntry>,
    pos: &Position,
    slot: CompareEngineSlot,
) -> Vec<&'a AnalysisCatalogEntry> {
    let mut options: Vec<_> = entries
        .iter()
        .chain(selected.filter(|s| !entries.iter().any(|e| e.id == s.id)))
        .filter(|entry| {
            if entry.status != "completed"
                || (entry.scope == "position" && entry.position_id != Some(pos.id))
                || (entry.scope == "game" && entry.game_no != Some(pos.game_no))
            {
                return false;
            }
            if slot == CompareEngineSlot::Xg {
                return entry.source == "imported" && is_xg_engine(&entry.engine);
            }
            if entry.source != "native" {
                return false;
            }
            if let Some(job) = entry.job.as_ref() {
                return match slot {
                    CompareEngineSlot::Xg => false,
                    CompareEngineSlot::Gnubg => job.engine_snapshot.engine_id == "gnubg",
                    CompareEngineSlot::NeonGammon => job.engine_snapshot.engine_id == "neongammon",
                    CompareEngineSlot::Tachiai => job.engine_snapshot.engine_id == "tachiai",
                    CompareEngineSlot::TachiaiEnhanced => {
                        job.engine_snapshot.engine_id == "tachiai_enhanced"
                    }
                    CompareEngineSlot::Puretd => job.engine_snapshot.engine_id == "puretd",
                };
            }
            let engine = entry.engine.to_ascii_lowercase();
            let names: &[&str] = match slot {
                CompareEngineSlot::Xg => &[],
                CompareEngineSlot::Gnubg => &["gnu backgammon", "gnubg"],
                CompareEngineSlot::NeonGammon => &["neongammon"],
                CompareEngineSlot::Tachiai if engine.starts_with("tachiai enhanced") => &[],
                CompareEngineSlot::Tachiai => &["tachiai", "bgblitz"],
                CompareEngineSlot::TachiaiEnhanced => &["tachiai enhanced", "tachiai_enhanced"],
                CompareEngineSlot::Puretd => &["puretd"],
            };
            names.iter().any(|name| {
                engine.strip_prefix(*name).is_some_and(|rest| {
                    !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                })
            })
        })
        .collect();
    options.sort_by_key(|e| Reverse((e.job.as_ref().map(|job| job.plies), e.created_at)));
    options
}

/// Translates a forced pass and leaves the exact route of a play as it is.
pub fn route_label(locale: Locale, route: &str) -> String {
    if route.contains('/') {
        route.to_owned()
    } else {
        localize_decision(locale, route)
    }
}

/// The checkers of a play from the highest point down, with equal ones counted. Match
/// files and engines order and count them differently.
pub fn in_order(play: &str) -> String {
    let mut checkers: Vec<(String, usize)> = Vec::new();
    for checker in play.split_whitespace() {
        if !checker.contains('/') {
            return play.to_owned();
        }
        let (path, copies) = checker
            .strip_suffix(')')
            .and_then(|checker| checker.split_once('('))
            .and_then(|(path, copies)| Some((path, copies.parse().ok()?)))
            .unwrap_or((checker, 1));
        let route = |path: &str| path.replace('*', "");
        match checkers.iter_mut().find(|(p, _)| route(p) == route(path)) {
            Some((known, count)) => {
                // Only the first of two checkers hits.
                if path.contains('*') {
                    *known = path.to_owned();
                }
                *count += copies;
            }
            None => checkers.push((path.to_owned(), copies)),
        }
    }
    checkers.sort_by_cached_key(|(path, _)| std::cmp::Reverse(points(path)));
    let checkers = checkers.into_iter().map(|(path, count)| match count {
        1 => path,
        count => format!("{path}({count})"),
    });
    checkers.collect::<Vec<_>>().join(" ")
}

/// The points that the checkers of a play touch, for sorting. The bar is 25 and off is 0.
pub fn points(play: &str) -> Vec<u8> {
    let paths = play.split_whitespace().map(|checker| {
        let (path, _) = checker.split_once('(').unwrap_or((checker, ""));
        path
    });
    paths
        .flat_map(|path| path.split('/'))
        .map(|point| match point.trim_end_matches('*') {
            "bar" => 25,
            point => point.parse().unwrap_or(0),
        })
        .collect()
}

/// A play or cube action as the lists write it, without its position.
pub fn play_label(locale: Locale, notation: &str) -> String {
    in_order(&localize_decision(locale, &in_order(notation)))
}

/// Format the label with the original position so intermediate hits survive compaction.
pub fn candidate_notation(locale: Locale, pos: &Position, notation: &str) -> String {
    let board = <[i32; 26]>::try_from(pos.board.as_slice())
        .ok()
        .filter(|b| b.iter().all(|&v| i8::try_from(v).is_ok()))
        .map(|b| b.map(|v| v as i8));
    let context = || {
        let [first, second] = pos.dice.as_slice() else {
            return None;
        };
        Some(CheckerPositionRef {
            board: board.as_ref()?,
            player: u8::try_from(pos.player).ok()?,
            dice: [u8::try_from(*first).ok()?, u8::try_from(*second).ok()?],
        })
    };
    let play = localize_decision_in_position(locale, &in_order(notation), context());
    with_hits(pos, &in_order(&play))
}

/// Marks the hits that a source leaves out, so that a play reads the same everywhere.
fn with_hits(pos: &Position, play: &str) -> String {
    let blot = |point: &str| {
        let point: usize = point
            .parse()
            .ok()
            .filter(|point| (1..=24).contains(point))?;
        let (index, blot) = if pos.player == 0 {
            (point, -1)
        } else {
            (25 - point, 1)
        };
        (pos.board.get(index) == Some(&blot)).then_some(point)
    };
    if !play.contains('/') {
        return play.to_owned();
    }
    let mut hit = Vec::new();
    let checkers = play.split_whitespace().map(|checker| {
        let (path, copies) = checker
            .find('(')
            .map_or((checker, ""), |at| checker.split_at(at));
        let points = path.split('/').enumerate().map(|(i, point)| {
            let marked = point.trim_end_matches('*');
            match blot(marked).filter(|blot| i > 0 && !hit.contains(blot)) {
                Some(blot) => {
                    hit.push(blot);
                    format!("{marked}*")
                }
                None => marked.to_owned(),
            }
        });
        points.collect::<Vec<_>>().join("/") + copies
    });
    checkers.collect::<Vec<_>>().join(" ")
}

pub fn board_key(pos: &Position, notation: &str) -> String {
    if let (Ok(board), Ok(player), Ok(dice)) = (
        pos.board.as_slice().try_into(),
        u8::try_from(pos.player),
        pos.dice
            .iter()
            .map(|&v| u8::try_from(v))
            .collect::<Result<Vec<_>, _>>(),
    ) && let neondojo_board::MovePreview::Ok { board: after, .. } =
        neondojo_board::project_move(board, player, &dice, notation)
    {
        return format!("board:{after:?}");
    }
    format!("notation:{}", notation.trim())
}

pub struct CandidateCompareRow<'a> {
    pub display_notation: &'a str,
    pub played: bool,
    pub reference: usize,
    pub slots: [Option<&'a CheckerCandidate>; CompareEngineSlot::COUNT],
}

impl CandidateCompareRow<'_> {
    pub fn delta(&self, column: usize) -> Option<f64> {
        self.slots[column]?.delta(self.slots[self.reference]?)
    }
}

pub fn build_candidate_compare_rows<'a>(
    position: &Position,
    columns: [&'a [CheckerCandidate]; CompareEngineSlot::COUNT],
    sort: Option<CompareEngineSlot>,
) -> Vec<CandidateCompareRow<'a>> {
    let mut keys = HashMap::new();
    let mut key_for = |notation: &str| {
        keys.entry(notation.to_owned())
            .or_insert_with(|| board_key(position, notation))
            .clone()
    };
    let played = key_for(&position.notation);
    let mut rows: Vec<CandidateCompareRow> = Vec::new();
    let mut indices = HashMap::new();
    for (index, candidates) in columns.iter().enumerate() {
        for candidate in *candidates {
            let key = key_for(candidate.preview());
            let i = indices.entry(key.clone()).or_insert_with(|| {
                rows.push(CandidateCompareRow {
                    display_notation: &candidate.notation,
                    played: key == played,
                    reference: 0,
                    slots: [None; CompareEngineSlot::COUNT],
                });
                rows.len() - 1
            });
            rows[*i].slots[index].get_or_insert(candidate);
        }
    }
    sort_by_delta(&mut rows, sort);
    rows
}

pub(super) fn sort_by_delta(rows: &mut [CandidateCompareRow<'_>], sort: Option<CompareEngineSlot>) {
    if let Some(slot) = sort {
        rows.sort_by(|a, b| {
            let magnitude =
                |row: &CandidateCompareRow| row.delta(slot as usize).map(f64::abs).unwrap_or(-1.0);
            magnitude(b).total_cmp(&magnitude(a))
        });
    }
}
