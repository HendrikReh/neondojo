//! Tactical themes of checker errors, for Insights.
//!
//! A checker error is described by what the best play does that the played
//! one does not, from the two resulting boards alone (the same board facts
//! [`move_explanation`](crate::move_explanation) shows). The engine's equity
//! loss stays the measure of how costly the error was; the theme only says
//! what kind of error it was.
//!
//! Each error gets one main theme, the first that applies in this order:
//!
//! 1. **Bearoff**: no contact before the play and all own checkers in home board `1..=6`.
//! 2. **Race**: no contact before the play with at least one own checker outside `1..=6`.
//! 3. **Hitting**: the plays send a different number of checkers to the bar.
//! 4. **Making points**: the plays hold a different number of points, or
//!    different home-board points.
//! 5. **Back checkers**: the plays leave a different number of checkers in
//!    the opponent's home board or on the bar.
//! 6. **Safety**: the opponent's hitting rolls differ by at least
//!    [`SHOT_MARGIN`] of 36.
//! 7. **Flexibility**: the plays differ in stacked or buried checkers, or in
//!    the longest prime.
//! 8. **Other**: none of these differ.
//!
//! Independently of the main theme, an error can carry several coach's notes
//! ([`CoachNote`]), stored as one bit each.

use crate::backgammon::board::{has_contact, local_board};
use crate::move_assessments::after_checker_play;
use crate::move_explanation::{PlayFacts, facts};
use serde::{Deserialize, Serialize};

/// Difference in the opponent's hitting rolls (out of 36) that makes one play
/// bolder or safer than the other.
pub const SHOT_MARGIN: i32 = 4;
/// Difference in stacked plus buried checkers that gives up flexibility.
pub const STACK_MARGIN: i32 = 2;
/// Prime length from which a longer prime counts as a missed prime.
pub const PRIME_LENGTH: i32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckerTheme {
    Hitting,
    MakingPoints,
    BackCheckers,
    Safety,
    Flexibility,
    Race,
    Bearoff,
    Other,
}

impl CheckerTheme {
    pub const ALL: [Self; 8] = [
        Self::Hitting,
        Self::MakingPoints,
        Self::BackCheckers,
        Self::Safety,
        Self::Flexibility,
        Self::Race,
        Self::Bearoff,
        Self::Other,
    ];

    /// The stored label (`decision_index.theme`).
    pub fn label(self) -> &'static str {
        match self {
            Self::Hitting => "hitting",
            Self::MakingPoints => "making_points",
            Self::BackCheckers => "back_checkers",
            Self::Safety => "safety",
            Self::Flexibility => "flexibility",
            Self::Race => "race",
            Self::Bearoff => "bearoff",
            Self::Other => "other",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|theme| theme.label() == label)
    }
}

/// A recurring pattern of checker errors. The discriminant is the note's bit
/// in `decision_index.theme_notes`, part of the library format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CoachNote {
    /// The best play hits; the played one does not.
    MissedHit = 0,
    /// The best play hits loose in the home board (leaving a blot there);
    /// the played one does not hit.
    MissedLooseHit = 1,
    /// The played play hits; the best one does not.
    NeedlessHit = 2,
    /// The best play holds more points.
    MissedPoint = 3,
    /// The played play leaves the opponent at least `SHOT_MARGIN` more
    /// hitting rolls.
    TooBold = 4,
    /// The played play leaves at least `SHOT_MARGIN` fewer hitting rolls.
    TooSafe = 5,
    /// The played play brings more back checkers out.
    RanTooSoon = 6,
    /// The best play brings more back checkers out.
    StayedBack = 7,
    /// The best play keeps more anchors in the opponent's home board.
    BrokeAnchor = 8,
    /// The played play stacks or buries at least `STACK_MARGIN` more checkers.
    Stacking = 9,
    /// The best play builds a longer prime of at least `PRIME_LENGTH` points.
    MissedPrime = 10,
}

impl CoachNote {
    pub const ALL: [Self; 11] = [
        Self::MissedHit,
        Self::MissedLooseHit,
        Self::NeedlessHit,
        Self::MissedPoint,
        Self::TooBold,
        Self::TooSafe,
        Self::RanTooSoon,
        Self::StayedBack,
        Self::BrokeAnchor,
        Self::Stacking,
        Self::MissedPrime,
    ];

    pub fn bit(self) -> i64 {
        1 << (self as u32)
    }

    /// The notes of a stored bit set, in [`CoachNote::ALL`] order.
    pub fn from_bits(bits: i64) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|note| bits & note.bit() != 0)
            .collect()
    }
}

/// The main theme and the coach's notes of one checker error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    pub theme: CheckerTheme,
    pub notes: i64,
}

/// Checkers the mover still has in the opponent's home board or on the bar,
/// on a mover-relative board.
fn back_checkers(local: &[i32; 26]) -> i32 {
    local[25].max(0)
        + local[19..=24]
            .iter()
            .map(|count| (*count).max(0))
            .sum::<i32>()
}

fn anchors(facts: &PlayFacts) -> usize {
    facts.points.iter().filter(|point| **point >= 19).count()
}

fn home_points(facts: &PlayFacts) -> Vec<i32> {
    facts
        .points
        .iter()
        .copied()
        .filter(|point| *point <= 6)
        .collect()
}

/// True when all of the mover's remaining checkers sit in their home board `1..=6`.
fn all_in_home_board(local: &[i32; 26]) -> bool {
    local[25] <= 0 && (7..=24).all(|point| local[point] <= 0)
}

/// Longest consecutive run of held points (`local[p] >= 2`) strictly in front
/// of at least one opponent checker (so the opponent actually has a checker
/// trapped behind the prime).
fn effective_prime(local: &[i32; 26]) -> i32 {
    let rearmost_opponent = if local[0] < 0 {
        0
    } else {
        (1..=24).find(|&p| local[p] < 0).unwrap_or(25)
    };
    let mut longest = 0;
    let mut run = 0;
    for &count in &local[(rearmost_opponent + 1).min(25)..25] {
        run = if count >= 2 { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest
}

/// Classify a checker error: `board` is the absolute board before the play,
/// `player` the mover (0 White, 1 Black). `None` when the plays are equal or
/// either notation is not a legal play of the roll.
pub fn classify(
    board: &[i32; 26],
    player: i32,
    dice: [i32; 2],
    best: &str,
    played: &str,
) -> Option<Classification> {
    compare(board, player, dice, best, played).map(|(_, classification)| classification)
}

/// Produce both inspector views from the same two legal boards and roll counts.
pub fn compare(
    board: &[i32; 26],
    player: i32,
    dice: [i32; 2],
    best: &str,
    played: &str,
) -> Option<(crate::move_explanation::MoveExplanation, Classification)> {
    if !(0..=1).contains(&player) || dice.iter().any(|die| !(1..=6).contains(die)) {
        return None;
    }
    let best_board = after_checker_play(*board, player, dice, best)?;
    let played_board = after_checker_play(*board, player, dice, played)?;
    if best_board == played_board {
        return None;
    }
    let before_local = local_board(board, player);
    let best_local = local_board(&best_board, player);
    let played_local = local_board(&played_board, player);
    let (b, p) = (facts(&best_board, player), facts(&played_board, player));
    let back = (back_checkers(&best_local), back_checkers(&played_local));

    let mut notes = 0;
    let mut note = |condition: bool, note: CoachNote| {
        if condition {
            notes |= note.bit();
        }
    };
    let best_hits = b.opponent_on_bar > p.opponent_on_bar;
    let before_opp_bar = (-before_local[0]).max(0);
    // A home-board loose hit leaves a blot on the exact home-board point where
    // an opponent blot sat before the play.
    let best_loose_home_hit =
        (1..=6).any(|point| before_local[point] == -1 && best_local[point] == 1);
    note(best_hits, CoachNote::MissedHit);
    note(
        best_hits && p.opponent_on_bar == before_opp_bar && best_loose_home_hit,
        CoachNote::MissedLooseHit,
    );
    note(
        p.opponent_on_bar > b.opponent_on_bar,
        CoachNote::NeedlessHit,
    );
    note(b.points.len() > p.points.len(), CoachNote::MissedPoint);
    note(
        p.hitting_rolls - b.hitting_rolls >= SHOT_MARGIN,
        CoachNote::TooBold,
    );
    note(
        b.hitting_rolls - p.hitting_rolls >= SHOT_MARGIN,
        CoachNote::TooSafe,
    );
    note(back.1 < back.0, CoachNote::RanTooSoon);
    note(back.1 > back.0, CoachNote::StayedBack);
    // Only fires when breaking an existing anchor that the best play kept.
    let broke_existing_anchor = (19..=24)
        .any(|point| before_local[point] >= 2 && best_local[point] >= 2 && played_local[point] < 2);
    note(
        broke_existing_anchor && anchors(&b) > anchors(&p),
        CoachNote::BrokeAnchor,
    );
    note(
        (p.stacked_checkers + p.deep_checkers) - (b.stacked_checkers + b.deep_checkers)
            >= STACK_MARGIN,
        CoachNote::Stacking,
    );
    let best_prime = effective_prime(&best_local);
    let played_prime = effective_prime(&played_local);
    note(
        best_prime > played_prime && best_prime >= PRIME_LENGTH,
        CoachNote::MissedPrime,
    );

    let theme = if !has_contact(&before_local) {
        if all_in_home_board(&before_local) {
            CheckerTheme::Bearoff
        } else {
            CheckerTheme::Race
        }
    } else if b.opponent_on_bar != p.opponent_on_bar {
        CheckerTheme::Hitting
    } else if b.points.len() != p.points.len() || home_points(&b) != home_points(&p) {
        CheckerTheme::MakingPoints
    } else if back.0 != back.1 {
        CheckerTheme::BackCheckers
    } else if (b.hitting_rolls - p.hitting_rolls).abs() >= SHOT_MARGIN {
        CheckerTheme::Safety
    } else if b.stacked_checkers != p.stacked_checkers
        || b.deep_checkers != p.deep_checkers
        || b.longest_prime != p.longest_prime
    {
        CheckerTheme::Flexibility
    } else {
        CheckerTheme::Other
    };
    // Races and bear-offs have no hits, shots or primes to speak of.
    if matches!(theme, CheckerTheme::Race | CheckerTheme::Bearoff) {
        notes = 0;
    }
    Some((
        crate::move_explanation::MoveExplanation { best: b, played: p },
        Classification { theme, notes },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backgammon::initial_board;

    fn notes(classification: &Classification) -> Vec<CoachNote> {
        CoachNote::from_bits(classification.notes)
    }

    /// An absolute board from White's (player 0) point counts: positive
    /// White, negative Black; `[0]` Black's bar, `[25]` White's bar.
    fn board(points: &[(usize, i32)]) -> [i32; 26] {
        let mut board = [0; 26];
        for (point, count) in points {
            board[*point] = *count;
        }
        board
    }

    #[test]
    fn opening_six_one_passing_up_the_bar_point_is_about_making_points() {
        let result = classify(&initial_board(), 0, [6, 1], "13/7 8/7", "24/18 6/5").unwrap();
        assert_eq!(result.theme, CheckerTheme::MakingPoints);
        assert!(notes(&result).contains(&CoachNote::MissedPoint));
        // 24/18 6/5 also leaves two blots in direct range.
        assert!(notes(&result).contains(&CoachNote::TooBold));
        assert!(notes(&result).contains(&CoachNote::RanTooSoon));
    }

    #[test]
    fn the_same_play_in_another_order_is_not_an_error() {
        assert_eq!(
            classify(&initial_board(), 0, [6, 1], "13/7 8/7", "8/7 13/7"),
            None
        );
    }

    #[test]
    fn illegal_notation_is_not_classified() {
        assert_eq!(
            classify(&initial_board(), 0, [6, 1], "13/7 8/7", "24/16"),
            None
        );
    }

    #[test]
    fn a_missed_loose_hit_in_the_home_board() {
        // White to play 2-1 with a Black blot on White's 4 point: 6/4* hits
        // loose; 13/10 does not hit at all.
        let start = board(&[
            (4, -1),
            (6, 5),
            (8, 3),
            (13, 5),
            (24, 2),
            (1, -1),
            (12, -5),
            (17, -3),
            (19, -5),
        ]);
        // 6/4* 6/5 hits loose and slots; 13/10 neither hits nor slots.
        let result = classify(&start, 0, [2, 1], "6/4* 6/5", "13/10").unwrap();
        assert_eq!(result.theme, CheckerTheme::Hitting);
        assert!(notes(&result).contains(&CoachNote::MissedHit));
        assert!(notes(&result).contains(&CoachNote::MissedLooseHit));
        assert!(!notes(&result).contains(&CoachNote::NeedlessHit));
    }

    #[test]
    fn hitting_when_the_best_play_does_not_is_a_needless_hit() {
        let start = board(&[
            (4, -1),
            (6, 5),
            (8, 3),
            (13, 5),
            (24, 2),
            (1, -1),
            (12, -5),
            (17, -3),
            (19, -5),
        ]);
        let result = classify(&start, 0, [2, 1], "13/10", "6/4* 6/5").unwrap();
        assert_eq!(result.theme, CheckerTheme::Hitting);
        // Hitting loose also leaves two blots in the home board.
        assert_eq!(notes(&result), [CoachNote::NeedlessHit, CoachNote::TooBold]);
    }

    #[test]
    fn safe_hit_with_unrelated_home_blot_is_not_missed_loose_hit() {
        // White already has an unrelated blot on point 2, and Black has a blot
        // on point 4. With 4-2, 8/4* 6/4 makes the 4-point (safe hit!) while
        // the blot on 2 stays untouched; 13/9 13/11 does not hit.
        let start = board(&[
            (2, 1),
            (4, -1),
            (6, 4),
            (8, 3),
            (13, 5),
            (24, 2),
            (1, -1),
            (12, -5),
            (17, -3),
            (19, -5),
        ]);
        let result = classify(&start, 0, [4, 2], "8/4* 6/4", "13/9 13/11").unwrap();
        assert_eq!(result.theme, CheckerTheme::Hitting);
        assert!(notes(&result).contains(&CoachNote::MissedHit));
        assert!(
            !notes(&result).contains(&CoachNote::MissedLooseHit),
            "hitting safely to make the 4-point is not a loose hit"
        );
    }

    #[test]
    fn broke_anchor_requires_breaking_an_existing_anchor() {
        // White has split back checkers on 24 and 22 (no anchor yet). With 4-2,
        // 24/20 22/20 makes a new anchor while 13/9 13/11 does not: NOT BrokeAnchor.
        let no_anchor = board(&[
            (6, 5),
            (8, 3),
            (13, 5),
            (22, 1),
            (24, 1),
            (1, -2),
            (12, -5),
            (17, -3),
            (19, -5),
        ]);
        let missed_new = classify(&no_anchor, 0, [4, 2], "24/20 22/20", "13/9 13/11").unwrap();
        assert!(
            !notes(&missed_new).contains(&CoachNote::BrokeAnchor),
            "failing to make a new anchor must not fire BrokeAnchor"
        );

        // White already holds the 20-anchor (2 checkers). Best keeps it (13/7 8/7);
        // played breaks it (20/14 6/5): MUST fire BrokeAnchor.
        let with_anchor = board(&[
            (6, 5),
            (8, 3),
            (13, 5),
            (20, 2),
            (1, -2),
            (12, -5),
            (17, -3),
            (19, -5),
        ]);
        let broke = classify(&with_anchor, 0, [6, 1], "13/7 8/7", "20/14 6/5").unwrap();
        assert!(
            notes(&broke).contains(&CoachNote::BrokeAnchor),
            "breaking an existing anchor must fire BrokeAnchor"
        );
    }

    #[test]
    fn missed_prime_requires_an_opponent_checker_behind_the_prime() {
        // White holds 4, 5, 6 and can make the 7-point (4-prime on 4..=7) with 6-1 (13/7 8/7).
        // Case A: Black has a checker on 1 (behind 4..=7) -> MissedPrime fires.
        let trapped = board(&[
            (4, 2),
            (5, 2),
            (6, 4),
            (8, 3),
            (13, 4),
            (1, -2),
            (12, -5),
            (17, -3),
            (19, -5),
        ]);
        let result_trapped = classify(&trapped, 0, [6, 1], "13/7 8/7", "13/6").unwrap();
        assert!(
            notes(&result_trapped).contains(&CoachNote::MissedPrime),
            "4-prime in front of Black checker on 1 must fire MissedPrime"
        );

        // Case B: Black has NO checker behind 4..=7 (rearmost Black checker is on 12,
        // still in contact with White on 13). Making 7 does not prime Black -> NO MissedPrime.
        let escaped = board(&[
            (4, 2),
            (5, 2),
            (6, 4),
            (8, 3),
            (13, 4),
            (12, -5),
            (17, -5),
            (19, -5),
        ]);
        let result_escaped = classify(&escaped, 0, [6, 1], "13/7 8/7", "13/6").unwrap();
        assert!(
            !notes(&result_escaped).contains(&CoachNote::MissedPrime),
            "4-prime with no opponent checker behind it must not fire MissedPrime"
        );
    }

    #[test]
    fn bearoff_and_race_without_contact_are_separated_and_have_no_notes() {
        // Non-contact bearoff: all White checkers in 1..=6.
        let bearoff = board(&[(1, 3), (2, 3), (3, 3), (4, 3), (5, 3), (19, -15)]);
        let result = classify(&bearoff, 0, [4, 1], "4/off 1/off", "5/1 5/4").unwrap();
        assert_eq!(result.theme, CheckerTheme::Bearoff);
        assert_eq!(result.notes, 0);

        // Non-contact race: White still has checkers outside the home board.
        let race = board(&[(4, 3), (6, 6), (10, 4), (12, 2), (19, -15)]);
        let result = classify(&race, 0, [4, 2], "12/8 10/8", "10/6 6/4").unwrap();
        assert_eq!(result.theme, CheckerTheme::Race);
        assert_eq!(result.notes, 0);
    }

    #[test]
    fn black_errors_are_classified_from_black_side() {
        // The mirrored opening 6-1 for Black (player 1).
        let result = classify(&initial_board(), 1, [6, 1], "13/7 8/7", "24/18 6/5").unwrap();
        assert_eq!(result.theme, CheckerTheme::MakingPoints);
        assert!(notes(&result).contains(&CoachNote::MissedPoint));
    }

    #[test]
    fn note_bits_round_trip_in_order() {
        let bits = CoachNote::TooSafe.bit() | CoachNote::MissedHit.bit();
        assert_eq!(
            CoachNote::from_bits(bits),
            [CoachNote::MissedHit, CoachNote::TooSafe]
        );
        for theme in CheckerTheme::ALL {
            assert_eq!(CheckerTheme::from_label(theme.label()), Some(theme));
        }
    }
}
