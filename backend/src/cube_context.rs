//! Match context for a cube decision: away scores, cube state and the
//! dead-cube take point from a match equity table.

use crate::backgammon::ids::{Field, MatchId};
use crate::player_insights::ScoreSituation;
pub use crate::practice::evaluation::CubeChances;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

const MET_JSON: &str = include_str!("met_kazaross_xg2.json");
const MET_LENGTH: usize = 25;

#[derive(Deserialize)]
struct MatchEquityTable {
    name: String,
    /// Row: the player's away score minus one. Column: the opponent's.
    /// A one-away entry is the Crawford game.
    pre_crawford: Vec<Vec<f64>>,
    /// The trailer's match winning chance after the Crawford game, by away score.
    post_crawford: Vec<f64>,
}

fn table() -> &'static MatchEquityTable {
    static TABLE: OnceLock<MatchEquityTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let table: MatchEquityTable =
            serde_json::from_str(MET_JSON).expect("embedded match equity table is valid JSON");
        assert!(
            table.pre_crawford.len() == MET_LENGTH
                && table.pre_crawford.iter().all(|row| row.len() == MET_LENGTH)
                && table.post_crawford.len() == MET_LENGTH,
            "embedded match equity table has the wrong shape"
        );
        table
    })
}

/// Match winning chance for a player who needs `away` points against an
/// opponent who needs `opponent_away`, at the start of a game.
/// `post_crawford` selects the table used when exactly one side is one away.
fn match_winning_chance(away: i32, opponent_away: i32, post_crawford: bool) -> Option<f64> {
    if away <= 0 {
        return Some(1.0);
    }
    if opponent_away <= 0 {
        return Some(0.0);
    }
    let index = |value: i32| {
        usize::try_from(value - 1)
            .ok()
            .filter(|index| *index < MET_LENGTH)
    };
    let (own, other) = (index(away)?, index(opponent_away)?);
    let table = table();
    if post_crawford && away != opponent_away {
        if opponent_away == 1 {
            return Some(table.post_crawford[own]);
        }
        if away == 1 {
            return Some(1.0 - table.post_crawford[other]);
        }
    }
    Some(table.pre_crawford[own][other])
}

/// Minimum game winning chance at which taking breaks even, ignoring gammons
/// and any later use of the cube. `away` is `[taker, doubler]`; `cube` is the
/// value before the offer.
fn match_take_point(away: [i32; 2], cube: i32, post_crawford: bool) -> Option<f64> {
    let [taker, doubler] = away;
    // The score after this game decides which table applies: once the
    // Crawford game has been played, a one-away score stays post-Crawford.
    let chance = |taker_away: i32, doubler_away: i32| {
        match_winning_chance(taker_away, doubler_away, post_crawford)
    };
    let pass = chance(taker, doubler - cube)?;
    let win = chance(taker - 2 * cube, doubler)?;
    let lose = chance(taker, doubler - 2 * cube)?;
    let range = win - lose;
    (range > 0.0).then(|| ((pass - lose) / range).clamp(0.0, 1.0))
}

/// Doubler and taker Gammon Values (GV) on the doubled `2 * cube` game from
/// the match equity table. In money play both values are `0.5`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GammonValues {
    /// Extra value of a doubler gammon win relative to the win-loss swing at `2 * cube`.
    pub doubler: f64,
    /// Extra value of a taker gammon win relative to the win-loss swing at `2 * cube`.
    pub taker: f64,
}

/// Computes `(doubler_gv, taker_gv)` at cube stake `stake` (pass `2 * cube`
/// for a taken double). `away` is `[taker, doubler]`.
fn match_gammon_values(away: [i32; 2], stake: i32, post_crawford: bool) -> Option<GammonValues> {
    let [taker, doubler] = away;
    let chance =
        |own_away: i32, opp_away: i32| match_winning_chance(own_away, opp_away, post_crawford);
    let d_win = chance(doubler - stake, taker)?;
    let d_lose = chance(doubler, taker - stake)?;
    let range = d_win - d_lose;
    if range <= 0.0 {
        return None;
    }
    let d_gammon = chance(doubler - 2 * stake, taker)?;
    let t_win = chance(taker - stake, doubler)?;
    let t_gammon = chance(taker - 2 * stake, doubler)?;
    Some(GammonValues {
        doubler: ((d_gammon - d_win) / range).max(0.0),
        taker: ((t_gammon - t_win) / range).max(0.0),
    })
}

/// Player and opponent Gammon Values at the current live cube stake (`cube_value`).
/// Returns `0.5 / 0.5` for money play (`match_length <= 0`) and Kazaross-XG2 MET
/// values for point matches up to 25-away. `post_crawford` selects the table for
/// the scores this game can reach: pass `true` in the Crawford game too.
pub(crate) fn current_stake_gammon_values(
    match_length: i32,
    away_player: Option<i32>,
    away_opponent: Option<i32>,
    cube_value: i32,
    post_crawford: bool,
) -> Option<GammonValues> {
    if match_length <= 0 {
        return Some(GammonValues {
            doubler: 0.5,
            taker: 0.5,
        });
    }
    let (own, opp) = (away_player?, away_opponent?);
    match_gammon_values([opp, own], cube_value.max(1), post_crawford)
}

/// Linear conversion between normalized Equivalent Money Game (EMG) equity
/// (`+1.0` = single win at current cube, `-1.0` = single loss at current cube)
/// and Match Winning Chance (MWC ∈ `[0, 1]`) using the embedded Kazaross-XG2
/// match equity table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatchEquityConversion {
    /// MWC of winning a single game at the current cube.
    pub win_mwc: f64,
    /// MWC of losing a single game at the current cube.
    pub loss_mwc: f64,
    pub table: &'static str,
}

impl MatchEquityConversion {
    /// Builds a conversion for `player` (`0` White, `1` Black) from a GNUbg
    /// match ID. Returns `None` in money play or when the score is outside the
    /// 25-away match equity table.
    pub fn for_match_id(match_id: &str, player: i32) -> Option<Self> {
        if !(0..=1).contains(&player) {
            return None;
        }
        let id = MatchId::decode(match_id)?;
        let match_length = id.get(Field::LENGTH);
        if match_length <= 0 {
            return None;
        }
        let scores = [id.get(Field::SCORE_0), id.get(Field::SCORE_1)];
        if scores.iter().any(|&s| s >= match_length) {
            return None;
        }
        let away = scores.map(|s| match_length - s);
        // The MET describes the *next* game. If either player is already
        // one away, the Crawford game will be over by then.
        let post_crawford = away.contains(&1);
        let cube = 1 << id.get(Field::CUBE_LOG2);
        let own = away[player as usize];
        let opp = away[1 - player as usize];
        let win_mwc = match_winning_chance(own - cube, opp, post_crawford)?;
        let loss_mwc = match_winning_chance(own, opp - cube, post_crawford)?;
        if (win_mwc - loss_mwc).abs() <= f64::EPSILON {
            return None;
        }
        Some(Self {
            win_mwc,
            loss_mwc,
            table: table().name.as_str(),
        })
    }

    pub fn span(self) -> f64 {
        self.win_mwc - self.loss_mwc
    }

    /// Converts normalized cubeful EMG equity to MWC ∈ `[0, 1]`.
    pub fn emg_to_mwc(self, emg: f64) -> f64 {
        let mid = 0.5 * (self.win_mwc + self.loss_mwc);
        (mid + emg * 0.5 * self.span()).clamp(0.0, 1.0)
    }

    /// Converts MWC ∈ `[0, 1]` to normalized cubeful EMG equity.
    pub fn mwc_to_emg(self, mwc: f64) -> f64 {
        (2.0 * mwc - self.win_mwc - self.loss_mwc) / self.span()
    }

    /// Converts an EMG difference/loss to an MWC difference (fraction `0..=1`).
    pub fn delta_emg_to_mwc(self, delta_emg: f64) -> f64 {
        delta_emg * 0.5 * self.span()
    }

    /// Converts an MWC difference (fraction `0..=1`) to an EMG difference.
    pub fn delta_mwc_to_emg(self, delta_mwc: f64) -> f64 {
        delta_mwc * (2.0 / self.span())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TakePointBasis {
    /// 25 % in money play with a dead cube and no gammons.
    Money,
    /// Derived from the match equity table at this score.
    MatchEquityTable,
}

#[derive(Debug, Clone, Serialize)]
pub struct TakePoint {
    /// Game winning chance the taker needs, from 0 to 1.
    pub value: f64,
    pub basis: TakePointBasis,
    /// Match equity table name; absent in money play.
    pub table: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CubeContext {
    /// 0 is money play.
    pub match_length: i32,
    /// Points scored so far by White and Black.
    pub scores: [i32; 2],
    /// Points still needed by White and Black; absent in money play.
    pub away: Option<[i32; 2]>,
    pub crawford: bool,
    /// A one-away score after the Crawford game has been played.
    pub post_crawford: bool,
    /// Money play only.
    pub jacoby: Option<bool>,
    /// Cube value before a pending offer.
    pub cube_value: i32,
    /// 0 White, 1 Black, absent while the cube is centered.
    pub cube_owner: Option<i32>,
    /// Absolute color of the player who offers or considers the double.
    pub doubler: i32,
    /// Absent when no double is possible or the score is outside the table.
    pub take_point: Option<TakePoint>,
    /// Doubler and taker Gammon Values on the doubled cube; absent when no
    /// double is possible or the score is outside the match equity table.
    pub gammon_values: Option<GammonValues>,
    /// Score situation bucket from the doubler's perspective.
    pub score_situation: Option<ScoreSituation>,
}

pub(crate) fn decision_question_kind(kind: &str, played: &str) -> &'static str {
    if kind == "checker" {
        "checker"
    } else if matches!(played, "take" | "drop") {
        "cube_response"
    } else {
        "cube_offer"
    }
}

pub(crate) fn is_cube_practice_eligible(position: &crate::model::Position, response: bool) -> bool {
    crate::practice::cube_context(position, response).is_ok()
        && (response
            || crate::match_analysis::cube_analysis_available(
                &position.board,
                &position.gnubg_match_id,
                position.player,
                position.cube_enabled != Some(false),
            )
            .unwrap_or(false))
}

pub fn cube_context(match_id: &str, doubler: i32) -> Result<CubeContext, String> {
    if !(0..=1).contains(&doubler) {
        return Err("doubler must be 0 (White) or 1 (Black)".into());
    }
    let id = MatchId::decode(match_id).ok_or("Invalid GNUbg match ID")?;
    let match_length = id.get(Field::LENGTH);
    let scores = [id.get(Field::SCORE_0), id.get(Field::SCORE_1)];
    let cube_log = id.get(Field::CUBE_LOG2);
    let cube_value = 1 << cube_log;
    let cube_owner = match id.get(Field::CUBE_OWNER) {
        3 => None,
        owner @ 0..=1 => Some(owner),
        _ => return Err("Invalid cube owner in match ID".into()),
    };
    let crawford = id.get(Field::CRAWFORD) == 1;
    if match_length > 0 && scores.iter().any(|score| *score >= match_length) {
        return Err("Match ID describes a finished match".into());
    }
    let away = (match_length > 0).then(|| scores.map(|score| match_length - score));
    let post_crawford = !crawford && away.is_some_and(|away| away.contains(&1));
    let doubler_idx = usize::try_from(doubler).map_err(|_| "Invalid doubler")?;
    let taker_idx = usize::try_from(1 - doubler).map_err(|_| "Invalid doubler")?;
    let score_situation = ScoreSituation::classify(
        match_length,
        away.map(|a| a[doubler_idx]),
        away.map(|a| a[taker_idx]),
    );
    let (take_point, gammon_values) = if !id.can_double(doubler) {
        (None, None)
    } else if let Some(away) = away {
        let tp = match_take_point(
            [away[taker_idx], away[doubler_idx]],
            cube_value,
            post_crawford,
        )
        .map(|value| TakePoint {
            value,
            basis: TakePointBasis::MatchEquityTable,
            table: Some(table().name.clone()),
        });
        let gv = match_gammon_values(
            [away[taker_idx], away[doubler_idx]],
            2 * cube_value,
            post_crawford,
        );
        (tp, gv)
    } else {
        (
            Some(TakePoint {
                value: 0.25,
                basis: TakePointBasis::Money,
                table: None,
            }),
            Some(GammonValues {
                doubler: 0.5,
                taker: 0.5,
            }),
        )
    };
    Ok(CubeContext {
        match_length,
        scores,
        away,
        crawford,
        post_crawford,
        jacoby: (match_length == 0).then(|| id.get(Field::NO_JACOBY) == 0),
        cube_value,
        cube_owner,
        doubler,
        take_point,
        gammon_values,
        score_situation,
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CubeContextRequest {
    /// GNUbg match ID of the decision; a pending offer keeps the previous cube value.
    pub match_id: String,
    /// Absolute color of the player who doubles: 0 White, 1 Black.
    pub doubler: i32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CubeChancesRequest {
    /// The position of the cube decision, with its match context and the
    /// deciding player on roll.
    pub position: crate::model::Position,
    /// True for take or pass, where the opponent doubled.
    pub response: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backgammon::ids::match_id;

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 0.0005,
            "{actual} is not {expected}"
        );
    }

    #[test]
    fn table_is_symmetric_and_matches_published_entries() {
        close(match_winning_chance(2, 4, false).unwrap(), 0.6687);
        close(match_winning_chance(1, 2, false).unwrap(), 0.67736);
        for own in 1..=25 {
            for other in 1..=25 {
                close(
                    match_winning_chance(own, other, false).unwrap()
                        + match_winning_chance(other, own, false).unwrap(),
                    1.0,
                );
            }
        }
        assert_eq!(match_winning_chance(0, 3, false), Some(1.0));
        assert_eq!(match_winning_chance(3, -1, false), Some(0.0));
        assert_eq!(match_winning_chance(26, 3, false), None);
        close(match_winning_chance(3, 1, true).unwrap(), 0.32264);
        close(match_winning_chance(1, 3, true).unwrap(), 1.0 - 0.32264);
    }

    #[test]
    fn take_points_follow_the_table_at_reference_scores() {
        // Doubler 2-away, taker 4-away, centered cube: the double ends the match
        // for the doubler. Pass: 4a/1a Crawford = 0.18564. Win: 2a/2a = 0.5. Lose: 0.
        close(match_take_point([4, 2], 1, false).unwrap(), 0.18564 / 0.5);
        // Both 2-away: pass leaves 2a/1a Crawford = 0.32264; a take plays for the match.
        close(match_take_point([2, 2], 1, false).unwrap(), 0.32264);
        // Long matches approach the money take point of 25 %.
        let long = match_take_point([25, 25], 1, false).unwrap();
        assert!((0.22..0.27).contains(&long), "{long}");
    }

    #[test]
    fn context_decodes_score_cube_and_crawford() {
        // 7-point match, White 0, Black 1, White owns a 2-cube and is on roll.
        let id = match_id(7, [0, 1], 2, 0, false, false, 0, [0, 0]);
        let context = cube_context(&id, 0).unwrap();
        assert_eq!(context.match_length, 7);
        assert_eq!(context.away, Some([7, 6]));
        assert_eq!((context.cube_value, context.cube_owner), (2, Some(0)));
        assert!(!context.crawford && !context.post_crawford);
        let take = context.take_point.unwrap();
        assert_eq!(take.basis, TakePointBasis::MatchEquityTable);
        assert_eq!(take.table.as_deref(), Some("Kazaross-XG2"));
        assert!((0.15..0.35).contains(&take.value));
        // Black cannot redouble a cube White owns.
        assert!(cube_context(&id, 1).unwrap().take_point.is_none());

        let crawford = match_id(5, [4, 2], 1, 3, true, false, 1, [0, 0]);
        let context = cube_context(&crawford, 1).unwrap();
        assert!(context.crawford && !context.post_crawford);
        assert!(context.take_point.is_none());

        let post = match_id(5, [4, 2], 1, 3, false, false, 1, [0, 0]);
        let context = cube_context(&post, 1).unwrap();
        assert!(context.post_crawford);
        // Trailer 3-away doubles: pass leaves 2-away post-Crawford (0.48803 for
        // the trailer); a take decides 2 points: trailer 1-away or match over.
        let value = context.take_point.unwrap().value;
        close(value, (1.0 - 0.48803 - 0.5) / (1.0 - 0.5));

        let money = match_id(0, [0, 0], 1, 3, false, true, 0, [0, 0]);
        let context = cube_context(&money, 0).unwrap();
        assert_eq!(context.away, None);
        assert_eq!(context.jacoby, Some(true));
        assert_eq!(context.take_point.unwrap().basis, TakePointBasis::Money);
        assert_eq!(
            context.gammon_values,
            Some(GammonValues {
                doubler: 0.5,
                taker: 0.5
            })
        );
        assert_eq!(context.score_situation, Some(ScoreSituation::Money));
        assert!(cube_context("not-an-id", 0).is_err());
        assert!(cube_context(&money, 2).is_err());
    }

    #[test]
    fn gammon_values_and_score_situation_match_reference_scores() {
        // 2-away vs 4-away, centered 1-cube: doubler 2a wins the match on a single at 2-cube,
        // so doubler GV = 0.0 while taker winning a gammon at 2-cube wins the match (GV = 1.0).
        let id = match_id(5, [3, 1], 1, 3, false, false, 0, [0, 0]);
        let ctx = cube_context(&id, 0).unwrap();
        assert_eq!(ctx.score_situation, Some(ScoreSituation::GammonGo));
        let gv = ctx.gammon_values.unwrap();
        close(gv.doubler, 0.0);
        close(gv.taker, 1.0);

        // From Black's perspective (4-away vs 2-away), Black is GammonSave, doubler GV = 1.0, taker GV = 0.0.
        let ctx_b = cube_context(&id, 1).unwrap();
        assert_eq!(ctx_b.score_situation, Some(ScoreSituation::GammonSave));
        let gv_b = ctx_b.gammon_values.unwrap();
        close(gv_b.doubler, 1.0);
        close(gv_b.taker, 0.0);

        // 2-away vs 2-away: 2-cube plays for the match, both GVs = 0.0.
        let id_2a = match_id(5, [3, 3], 1, 3, false, false, 0, [0, 0]);
        let ctx_2a = cube_context(&id_2a, 0).unwrap();
        assert_eq!(ctx_2a.score_situation, Some(ScoreSituation::Even));
        let gv_2a = ctx_2a.gammon_values.unwrap();
        close(gv_2a.doubler, 0.0);
        close(gv_2a.taker, 0.0);
    }

    #[test]
    fn crawford_single_win_uses_post_crawford_successor_for_both_sides() {
        for crawford in [true, false] {
            let id = match_id(5, [2, 4], 1, 3, crawford, false, 0, [0, 0]);
            let trailer = MatchEquityConversion::for_match_id(&id, 0).unwrap();
            let leader = MatchEquityConversion::for_match_id(&id, 1).unwrap();
            close(trailer.emg_to_mwc(1.0), 0.48803);
            close(leader.emg_to_mwc(-1.0), 1.0 - 0.48803);
            close(trailer.delta_emg_to_mwc(0.1), 0.05 * 0.48803);
        }
    }

    #[test]
    fn emg_mwc_conversion_roundtrips_and_anchors_single_win_loss() {
        // 5-point match, 3-3 (2a/2a), centered 1-cube.
        let id = match_id(5, [3, 3], 1, 3, false, false, 0, [0, 0]);
        let conv = MatchEquityConversion::for_match_id(&id, 0).unwrap();
        close(conv.emg_to_mwc(1.0), 0.67736);
        close(conv.emg_to_mwc(-1.0), 0.32264);
        close(conv.emg_to_mwc(0.0), 0.5);
        close(conv.mwc_to_emg(0.67736), 1.0);
        close(conv.mwc_to_emg(0.32264), -1.0);
        close(conv.mwc_to_emg(conv.emg_to_mwc(0.37)), 0.37);
        close(conv.delta_mwc_to_emg(conv.delta_emg_to_mwc(0.12)), 0.12);

        // DMP (1a/1a): 75% MWC = +0.500 EMG.
        let dmp = match_id(5, [4, 4], 1, 3, false, false, 0, [0, 0]);
        let dmp_conv = MatchEquityConversion::for_match_id(&dmp, 0).unwrap();
        close(dmp_conv.mwc_to_emg(0.75), 0.5);
        close(dmp_conv.emg_to_mwc(0.5), 0.75);

        // Money play returns None.
        let money = match_id(0, [0, 0], 1, 3, false, true, 0, [0, 0]);
        assert!(MatchEquityConversion::for_match_id(&money, 0).is_none());
    }
}
