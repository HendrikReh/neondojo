//! Deterministic, player-on-roll position, move-delta, and match-context facts.
//!
//! Single source of truth for AI Assessment grounding (both match-level assessments
//! and single-position checkerplay explanations). All board coordinates, pip counts,
//! race deltas, structural features, move deltas, and Kazaross-XG2 gammon values are
//! computed deterministically in Rust so LLMs never have to count pips or mentally
//! flip board orientations.

use crate::{
    backgammon::board::{has_contact, local_board, validate},
    cube_context,
    game_plan::{self, GamePlan},
    move_assessments::after_checker_play,
    move_explanation,
    player_insights::ScoreSituation,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// Schema version emitted in `[CANONICAL_FACTS]` and NeonJudge trace metadata.
pub const FACTS_SCHEMA_VERSION: &str = "1.3";
/// Shortest prime described as trapping. From directly behind a five-point prime only a 6
/// can jump; behind shorter ones at least two of the six numbers can.
const TRAPPING_PRIME_MIN_LEN: i32 = 5;

/// One occupied point in player-on-roll numbering (`24` = player's ace/far point,
/// `1` = player's home 1-point; player moves `24 -> 1`, opponent moves `1 -> 24`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointOccupancy {
    pub point: i32,
    pub checkers: i32,
}

/// Exact opponent checkers sitting behind a player blot (able to advance toward it).
/// Opponent moves `0 (bar) -> 1 -> ... -> 24`, so only `q < blot_point` can hit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlotExposure {
    pub blot_point: i32,
    /// Opponent positions (`0` = opponent bar, `1..blot_point`) behind this blot.
    /// Empty means the blot is completely unhittable unless an opponent checker is hit first.
    pub opponent_shooters_behind: Vec<i32>,
}

/// Exact opponent bar-entry math when the opponent has 1+ checkers on the bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BarEntryFacts {
    pub opponent_on_bar: i32,
    /// Open points in player's home board (`1..=6` with `< 2` player checkers).
    pub open_home_points: Vec<i32>,
    /// Rolls out of 36 where opponent enters at least one checker (`36 - closed^2`).
    pub entering_rolls: i32,
    /// Rolls out of 36 where opponent dances completely (`closed^2`).
    pub dancing_rolls: i32,
    /// Rolls out of 36 where opponent enters two checkers (populated when `opponent_on_bar >= 2`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub double_entry_rolls: Option<i32>,
}

/// Deterministic facts for a single board snapshot in player-on-roll orientation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PositionSnapshotFacts {
    pub player_points: Vec<PointOccupancy>,
    pub opponent_points_in_player_numbering: Vec<PointOccupancy>,
    pub player_bar: i32,
    pub opponent_bar: i32,
    pub player_borne_off: i32,
    pub opponent_borne_off: i32,
    pub player_pips: i32,
    pub opponent_pips: i32,
    /// Signed `player_pips - opponent_pips` (negative = player ahead in the race).
    pub pip_diff: i32,
    /// Explicit natural-language label (`"ahead by N pips"`, `"behind by N pips"`, or `"tied"`).
    pub race_status: String,
    pub game_plan: GamePlan,
    pub opponent_plan: GamePlan,
    pub contact: bool,
    pub can_bear_off: bool,
    pub opponent_can_bear_off: bool,
    pub player_blots: Vec<i32>,
    pub opponent_blots: Vec<i32>,
    pub player_made_points: Vec<i32>,
    pub player_home_points_made: i32,
    pub opponent_home_points_made: i32,
    pub opponent_home_points_list: Vec<i32>,
    pub player_anchors: Vec<i32>,
    pub opponent_anchors: Vec<i32>,
    pub longest_prime: i32,
    pub longest_prime_range: Option<[i32; 2]>,
    /// Opponent positions (`0` = bar, `1..prime_lo`) sitting behind player's longest prime.
    pub player_prime_blocks_opp_points: Vec<i32>,
    pub opponent_longest_prime: i32,
    pub opponent_longest_prime_range: Option<[i32; 2]>,
    /// Exact number of opponent rolls out of 36 that can hit a player blot.
    pub hitting_rolls_faced: i32,
    /// Total pips lost across all 36 opponent rolls (divide by 36 for average).
    pub hit_pips_faced: i32,
    pub deep_checkers: i32,
    pub stacked_checkers: i32,
    pub player_backgame_candidate: bool,
    pub opponent_backgame_candidate: bool,
}

/// Deterministic before -> after consequences of one legal checker play.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveDeltaFacts {
    pub notation: String,
    pub after_player_pips: i32,
    pub after_opponent_pips: i32,
    pub after_pip_diff: i32,
    pub after_race_status: String,
    /// Exact count of distinct player checkers whose position changed.
    pub checkers_moved: i32,
    /// Exact player checker occupancy (`24 -> 1`) after the move.
    pub after_player_points: Vec<PointOccupancy>,
    /// Points (in player numbering) where an opponent blot was hit.
    pub hits_opponent_on: Vec<i32>,
    pub opponent_on_bar_after: i32,
    pub entered_from_bar_count: i32,
    pub borne_off_count: i32,
    pub points_made: Vec<i32>,
    pub points_broken: Vec<i32>,
    pub blots_after: Vec<i32>,
    pub blots_delta: i32,
    pub after_blot_exposures: Vec<BlotExposure>,
    pub hitting_rolls_faced_after: i32,
    pub hit_pips_faced_after: i32,
    pub longest_prime_after: i32,
    pub after_prime_range: Option<[i32; 2]>,
    /// Opponent positions (`0` = bar, `1..prime_lo`) behind the player's post-move prime.
    pub after_prime_blocks_opp_points: Vec<i32>,
    /// Exact opponent bar-entry roll math when `opponent_on_bar_after > 0`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opp_bar_entry_after: Option<BarEntryFacts>,
    pub home_points_made_after: i32,
    pub after_home_points_list: Vec<i32>,
    pub after_stacks_4plus: Vec<PointOccupancy>,
    pub contact_after: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabeledMoveDelta {
    pub label: String,
    #[serde(flatten)]
    pub delta: MoveDeltaFacts,
}

/// Match, cube, and Kazaross-XG2 score/gammon facts from the player-on-roll perspective.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchContextFacts {
    pub match_length: i32,
    pub is_money_game: bool,
    pub away_player: Option<i32>,
    pub away_opponent: Option<i32>,
    pub crawford: bool,
    pub post_crawford: bool,
    pub cube_value: i32,
    /// `"centered"`, `"player"`, or `"opponent"`.
    pub cube_owner: String,
    pub dead_cube: bool,
    pub score_situation: String,
    pub gammon_value_player: Option<f64>,
    pub gammon_value_opponent: Option<f64>,
    pub cube_single_wins_match_player: bool,
    pub cube_gammon_wins_match_player: bool,
    pub cube_bg_wins_match_player: bool,
    pub cube_single_wins_match_opponent: bool,
    pub cube_gammon_wins_match_opponent: bool,
    pub cube_bg_wins_match_opponent: bool,
}

/// Optional compact game-level context (omitted on standalone benchmark positions).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameContextFacts {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_no: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision_no: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checker_no: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_cube_action: Option<String>,
}

/// Input parameters for constructing [`MatchContextFacts`].
#[derive(Debug, Clone, Copy)]
pub struct MatchContextInput {
    pub match_length: i32,
    pub away_player: Option<i32>,
    pub away_opponent: Option<i32>,
    pub crawford: bool,
    pub cube_value: i32,
    /// `0` = centered, `1` = owned by player on roll, `-1` = owned by opponent.
    pub cube_owner_relative: i32,
}

/// Complete deterministic facts bundle injected into prompts via `[CANONICAL_FACTS]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanonicalPositionFacts {
    pub facts_schema_version: String,
    pub perspective: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dice: Option<[i32; 2]>,
    pub before: PositionSnapshotFacts,
    pub match_context: MatchContextFacts,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_context: Option<GameContextFacts>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub move_deltas: Vec<LabeledMoveDelta>,
}

/// Explicit natural-language race label so LLMs never invert lower-is-ahead pip math.
pub fn format_race_status(player_pips: i32, opponent_pips: i32) -> String {
    let diff = player_pips - opponent_pips;
    if diff < 0 {
        format!("ahead by {} pips", -diff)
    } else if diff > 0 {
        format!("behind by {} pips", diff)
    } else {
        "tied".into()
    }
}

/// Build [`PositionSnapshotFacts`] from a player-on-roll `local_board`
/// (`local[0] <= 0` opponent bar, `local[1..=24]` positive = player moving `24 -> 1`,
/// negative = opponent moving `1 -> 24`, `local[25] >= 0` player bar).
pub fn snapshot_from_local(local: &[i32; 26]) -> Result<PositionSnapshotFacts> {
    validate(local)?;
    let play_facts = move_explanation::facts(local, 0);
    let plans = game_plan::classify(local).map_err(anyhow::Error::msg)?;

    let mut player_points = Vec::new();
    let mut opponent_points = Vec::new();
    let mut opponent_blots = Vec::new();
    let mut player_on_board = local[25].max(0);
    let mut opponent_on_board = (-local[0]).max(0);

    for point in (1..=24usize).rev() {
        let count = local[point];
        if count > 0 {
            player_points.push(PointOccupancy {
                point: point as i32,
                checkers: count,
            });
            player_on_board += count;
        } else if count < 0 {
            let opp_count = -count;
            opponent_points.push(PointOccupancy {
                point: point as i32,
                checkers: opp_count,
            });
            if opp_count == 1 {
                opponent_blots.push(point as i32);
            }
            opponent_on_board += opp_count;
        }
    }
    opponent_blots.sort_unstable();

    let player_borne_off = (15 - player_on_board).max(0);
    let opponent_borne_off = (15 - opponent_on_board).max(0);

    let can_bear_off = local[7..=25].iter().all(|&n| n <= 0);
    let opponent_can_bear_off = local[0..=18].iter().all(|&n| n >= 0);
    let opponent_home_points_list: Vec<i32> = (19..=24usize)
        .filter(|&p| local[p] <= -2)
        .map(|p| p as i32)
        .collect();
    let opponent_home_points_made = opponent_home_points_list.len() as i32;

    let player_anchors: Vec<i32> = (19..=24)
        .filter(|&p| local[p] >= 2)
        .map(|p| p as i32)
        .collect();
    let opponent_anchors: Vec<i32> = (1..=6)
        .filter(|&p| local[p] <= -2)
        .map(|p| p as i32)
        .collect();

    let (longest_prime, longest_prime_range) = longest_prime_span(local);
    let player_prime_blocks_opp_points =
        opponent_points_behind_prime(local, longest_prime, longest_prime_range);
    let (opponent_longest_prime, opponent_longest_prime_range) = opponent_longest_prime_span(local);
    let contact = has_contact(local);
    let pip_diff = play_facts.pips - play_facts.opponent_pips;
    let player_backgame_candidate = contact && pip_diff > 0 && player_anchors.len() >= 2;
    let opponent_backgame_candidate = contact && pip_diff < 0 && opponent_anchors.len() >= 2;

    Ok(PositionSnapshotFacts {
        player_points,
        opponent_points_in_player_numbering: opponent_points,
        player_bar: local[25].max(0),
        opponent_bar: (-local[0]).max(0),
        player_borne_off,
        opponent_borne_off,
        player_pips: play_facts.pips,
        opponent_pips: play_facts.opponent_pips,
        pip_diff,
        race_status: format_race_status(play_facts.pips, play_facts.opponent_pips),
        game_plan: plans.white,
        opponent_plan: plans.black,
        contact,
        can_bear_off,
        opponent_can_bear_off,
        player_blots: play_facts.blots,
        opponent_blots,
        player_made_points: play_facts.points,
        player_home_points_made: play_facts.home_points,
        opponent_home_points_made,
        opponent_home_points_list,
        player_anchors,
        opponent_anchors,
        longest_prime,
        longest_prime_range,
        player_prime_blocks_opp_points,
        opponent_longest_prime,
        opponent_longest_prime_range,
        hitting_rolls_faced: play_facts.hitting_rolls,
        hit_pips_faced: play_facts.hit_pips,
        deep_checkers: play_facts.deep_checkers,
        stacked_checkers: play_facts.stacked_checkers,
        player_backgame_candidate,
        opponent_backgame_candidate,
    })
}

/// Build deterministic before -> after move delta facts on a player-on-roll `local_board`.
pub fn move_delta_from_local(
    local_before: &[i32; 26],
    dice: [i32; 2],
    notation: &str,
) -> Option<MoveDeltaFacts> {
    let before = move_explanation::facts(local_before, 0);
    let local_after = after_checker_play(*local_before, 0, dice, notation)?;
    let after = move_explanation::facts(&local_after, 0);

    let before_points: BTreeSet<i32> = before.points.iter().copied().collect();
    let after_points: BTreeSet<i32> = after.points.iter().copied().collect();
    let points_made: Vec<i32> = after_points.difference(&before_points).copied().collect();
    let points_broken: Vec<i32> = before_points.difference(&after_points).copied().collect();

    let hits_opponent_on: Vec<i32> = (1..=24usize)
        .filter(|&p| local_before[p] == -1 && local_after[p] >= 0)
        .map(|p| p as i32)
        .collect();

    let before_on_board: i32 = local_before.iter().map(|&c| c.max(0)).sum();
    let after_on_board: i32 = local_after.iter().map(|&c| c.max(0)).sum();
    let borne_off_count = (before_on_board - after_on_board).max(0);
    let entered_from_bar_count = (local_before[25].max(0) - local_after[25].max(0)).max(0);
    let checkers_moved: i32 = (1..=25usize)
        .map(|p| (local_before[p].max(0) - local_after[p].max(0)).max(0))
        .sum();

    let after_player_points: Vec<PointOccupancy> = (1..=24usize)
        .rev()
        .filter_map(|p| {
            let count = local_after[p];
            (count > 0).then_some(PointOccupancy {
                point: p as i32,
                checkers: count,
            })
        })
        .collect();
    let after_stacks_4plus: Vec<PointOccupancy> = after_player_points
        .iter()
        .filter(|occ| occ.checkers >= 4)
        .cloned()
        .collect();
    let after_home_points_list: Vec<i32> = (1..=6usize)
        .filter(|&p| local_after[p] >= 2)
        .map(|p| p as i32)
        .collect();
    let (after_prime_len, after_prime_range) = longest_prime_span(&local_after);
    let after_prime_blocks_opp_points =
        opponent_points_behind_prime(&local_after, after_prime_len, after_prime_range);
    let opp_bar_entry_after = compute_opp_bar_entry(&local_after);
    let after_blot_exposures: Vec<BlotExposure> = after
        .blots
        .iter()
        .map(|&blot_pt| {
            let mut shooters = Vec::new();
            if local_after[0] < 0 {
                shooters.push(0);
            }
            for (q, &count) in local_after
                .iter()
                .enumerate()
                .take(blot_pt as usize)
                .skip(1)
            {
                if count < 0 {
                    shooters.push(q as i32);
                }
            }
            BlotExposure {
                blot_point: blot_pt,
                opponent_shooters_behind: shooters,
            }
        })
        .collect();

    let after_pip_diff = after.pips - after.opponent_pips;
    let blots_delta = after.blots.len() as i32 - before.blots.len() as i32;

    Some(MoveDeltaFacts {
        notation: notation.trim().to_owned(),
        after_player_pips: after.pips,
        after_opponent_pips: after.opponent_pips,
        after_pip_diff,
        after_race_status: format_race_status(after.pips, after.opponent_pips),
        checkers_moved,
        after_player_points,
        hits_opponent_on,
        opponent_on_bar_after: after.opponent_on_bar,
        entered_from_bar_count,
        borne_off_count,
        points_made,
        points_broken,
        blots_after: after.blots,
        blots_delta,
        after_blot_exposures,
        hitting_rolls_faced_after: after.hitting_rolls,
        hit_pips_faced_after: after.hit_pips,
        longest_prime_after: after.longest_prime,
        after_prime_range,
        after_prime_blocks_opp_points,
        opp_bar_entry_after,
        home_points_made_after: after.home_points,
        after_home_points_list,
        after_stacks_4plus,
        contact_after: has_contact(&local_after),
    })
}

/// Build [`MatchContextFacts`] using NeonDojo's embedded Kazaross-XG2 match equity table.
pub fn build_match_context(input: MatchContextInput) -> MatchContextFacts {
    let is_money_game = input.match_length <= 0;
    let away_player = (!is_money_game).then_some(input.away_player).flatten();
    let away_opponent = (!is_money_game).then_some(input.away_opponent).flatten();
    let post_crawford =
        !is_money_game && !input.crawford && (away_player == Some(1) || away_opponent == Some(1));
    let cube_value = input.cube_value.max(1);
    let cube_owner = match input.cube_owner_relative {
        1 => "player",
        -1 => "opponent",
        _ => "centered",
    }
    .to_owned();

    let dead_cube = !is_money_game
        && (input.crawford
            || away_player.is_some_and(|a| cube_value >= a)
                && away_opponent.is_some_and(|o| cube_value >= o)
            || (input.cube_owner_relative == 1 && away_player.is_some_and(|a| cube_value >= a))
            || (input.cube_owner_relative == -1 && away_opponent.is_some_and(|o| cube_value >= o)));

    let score_situation = if is_money_game {
        "money".to_owned()
    } else if input.crawford {
        "crawford".to_owned()
    } else if post_crawford {
        "post_crawford".to_owned()
    } else {
        ScoreSituation::classify(input.match_length, away_player, away_opponent)
            .map(|s| format!("{s:?}").to_lowercase())
            .unwrap_or_else(|| "match".to_owned())
    };

    // Every one-away score reached from the Crawford game is post-Crawford, so
    // its successor equities come from the post-Crawford table as well (the
    // convention `MatchEquityConversion` uses).
    let gvs = cube_context::current_stake_gammon_values(
        input.match_length,
        away_player,
        away_opponent,
        cube_value,
        post_crawford || input.crawford,
    );

    let cube_single_wins_match_player =
        !is_money_game && away_player.is_some_and(|a| cube_value >= a);
    let cube_gammon_wins_match_player =
        !is_money_game && away_player.is_some_and(|a| cube_value * 2 >= a);
    let cube_bg_wins_match_player =
        !is_money_game && away_player.is_some_and(|a| cube_value * 3 >= a);
    let cube_single_wins_match_opponent =
        !is_money_game && away_opponent.is_some_and(|o| cube_value >= o);
    let cube_gammon_wins_match_opponent =
        !is_money_game && away_opponent.is_some_and(|o| cube_value * 2 >= o);
    let cube_bg_wins_match_opponent =
        !is_money_game && away_opponent.is_some_and(|o| cube_value * 3 >= o);

    MatchContextFacts {
        match_length: input.match_length.max(0),
        is_money_game,
        away_player,
        away_opponent,
        crawford: input.crawford,
        post_crawford,
        cube_value,
        cube_owner,
        dead_cube,
        score_situation,
        gammon_value_player: gvs.map(|g| round3(g.doubler)),
        gammon_value_opponent: gvs.map(|g| round3(g.taker)),
        cube_single_wins_match_player,
        cube_gammon_wins_match_player,
        cube_bg_wins_match_player,
        cube_single_wins_match_opponent,
        cube_gammon_wins_match_opponent,
        cube_bg_wins_match_opponent,
    }
}

/// Build a full [`CanonicalPositionFacts`] bundle from a player-on-roll `local_board`.
pub fn build_from_local(
    local: &[i32; 26],
    dice: Option<[i32; 2]>,
    match_ctx: MatchContextInput,
    game_ctx: Option<GameContextFacts>,
    labeled_moves: &[(&str, &str)],
) -> Result<CanonicalPositionFacts> {
    let before = snapshot_from_local(local)?;
    let match_context = build_match_context(match_ctx);
    let mut move_deltas = Vec::new();
    if let Some(roll) = dice {
        for &(label, notation) in labeled_moves {
            let trimmed = notation.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(delta) = move_delta_from_local(local, roll, trimmed) {
                move_deltas.push(LabeledMoveDelta {
                    label: label.to_owned(),
                    delta,
                });
            }
        }
    }
    Ok(CanonicalPositionFacts {
        facts_schema_version: FACTS_SCHEMA_VERSION.to_owned(),
        perspective: "player_on_roll_moves_24_to_1".to_owned(),
        dice,
        before,
        match_context,
        game_context: game_ctx,
        move_deltas,
    })
}

/// Build a full [`CanonicalPositionFacts`] bundle from NeonDojo's absolute board.
pub fn build_from_absolute(
    board: &[i32; 26],
    player: i32,
    dice: Option<[i32; 2]>,
    match_ctx: MatchContextInput,
    game_ctx: Option<GameContextFacts>,
    labeled_moves: &[(&str, &str)],
) -> Result<CanonicalPositionFacts> {
    ensure!((0..=1).contains(&player), "player must be 0 or 1");
    let local = local_board(board, player);
    build_from_local(&local, dice, match_ctx, game_ctx, labeled_moves)
}

impl CanonicalPositionFacts {
    /// Render a compact, unambiguous `[CANONICAL_FACTS]` section meant to be
    /// prepended automatically to every user prompt (default or custom).
    pub fn render_canonical_block(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "[CANONICAL_FACTS v{}]", self.facts_schema_version);
        let _ = writeln!(
            out,
            "Perspective: Player on roll moves 24 -> 1 (home board 1-6). Opponent moves 1 -> 24 (opponent home board 19-24)."
        );

        let mc = &self.match_context;
        let b = &self.before;
        let player_gv_str = if b.opponent_borne_off > 0 {
            "IMPOSSIBLE (opponent already bore off)".to_owned()
        } else if !mc.is_money_game && mc.away_player == Some(1) {
            "0.000 (player 1-away)".to_owned()
        } else {
            fmt_opt_f64(mc.gammon_value_player)
        };
        let opp_gv_str = if b.player_borne_off > 0 {
            "IMPOSSIBLE (player already bore off)".to_owned()
        } else if !mc.is_money_game && mc.away_opponent == Some(1) {
            "0.000 (opponent 1-away; losing a gammon costs zero extra)".to_owned()
        } else {
            fmt_opt_f64(mc.gammon_value_opponent)
        };

        if mc.is_money_game {
            let _ = writeln!(
                out,
                "Match: Money Game | Cube: {} (owner: {}) | Gammon values: player={}, opponent={}",
                mc.cube_value, mc.cube_owner, player_gv_str, opp_gv_str,
            );
        } else {
            let cube_stakes = fmt_cube_stakes(mc, b);
            let _ = writeln!(
                out,
                "Match: {}-pt | Away: player {}-away vs opponent {}-away | Situation: {} | Crawford: {} | Post-Crawford: {} | Cube: {} (owner: {}, dead: {}) | Gammon values: player={}, opponent={}{}",
                mc.match_length,
                fmt_opt_i32(mc.away_player),
                fmt_opt_i32(mc.away_opponent),
                mc.score_situation,
                mc.crawford,
                mc.post_crawford,
                mc.cube_value,
                mc.cube_owner,
                mc.dead_cube,
                player_gv_str,
                opp_gv_str,
                cube_stakes,
            );
        }

        if let Some(gc) = &self.game_context {
            let mut parts = Vec::new();
            if let Some(g) = gc.game_no {
                parts.push(format!("game {g}"));
            }
            if let Some(d) = gc.decision_no {
                parts.push(format!("decision {d}"));
            }
            if let Some(c) = gc.checker_no {
                parts.push(format!("checker ply {c}"));
            }
            if let Some(prev) = &gc.previous_cube_action {
                parts.push(format!("previous cube: {prev}"));
            }
            if !parts.is_empty() {
                let _ = writeln!(out, "Game: {}", parts.join(" | "));
            }
        }

        if let Some([d1, d2]) = self.dice {
            if d1 == d2 {
                let _ = writeln!(
                    out,
                    "Dice to play: {d1}-{d2} (double, 4 dice, {} pips total, moves 1-4 checkers)",
                    d1 * 4
                );
            } else {
                let _ = writeln!(
                    out,
                    "Dice to play: {d1}-{d2} (non-double, 2 dice, {} pips total, moves 1-2 checkers)",
                    d1 + d2
                );
            }
        }

        let _ = writeln!(
            out,
            "Before-move Pips: Player {} vs Opponent {} (diff {:+}, Player is {})",
            b.player_pips, b.opponent_pips, b.pip_diff, b.race_status
        );
        let _ = writeln!(
            out,
            "Player Checkers (24->1): {} | Bar: {} | Borne off: {}",
            fmt_points(&b.player_points),
            b.player_bar,
            b.player_borne_off
        );
        let _ = writeln!(
            out,
            "Opponent Checkers (in player numbering 24->1; opponent moves 1->24): {} | Bar: {} | Borne off: {}",
            fmt_points(&b.opponent_points_in_player_numbering),
            b.opponent_bar,
            b.opponent_borne_off
        );
        let prime_desc = fmt_prime_with_opp_behind(
            b.longest_prime,
            b.longest_prime_range,
            &b.player_prime_blocks_opp_points,
        );
        let opp_prime_desc = match b.opponent_longest_prime_range {
            Some([lo, hi]) if b.opponent_longest_prime >= 2 => {
                format!("{} ({lo}-{hi})", b.opponent_longest_prime)
            }
            _ => b.opponent_longest_prime.to_string(),
        };
        let _ = writeln!(
            out,
            "Structure: plan={:?}, opponent_plan={:?}, contact={}, can_bear_off={}, player_home_points={} of 6, opp_home_points={} of 6 ({:?}), longest_prime={}, opp_longest_prime={}, player_anchors_in_opp_home={:?}, opp_anchors_in_your_home={:?}, player_blots={:?}, opp_blots={:?}, opp_shots_against_you={}/36 (avg_hit_pips={:.2})",
            b.game_plan,
            b.opponent_plan,
            b.contact,
            b.can_bear_off,
            b.player_home_points_made,
            b.opponent_home_points_made,
            b.opponent_home_points_list,
            prime_desc,
            opp_prime_desc,
            b.player_anchors,
            b.opponent_anchors,
            b.player_blots,
            b.opponent_blots,
            b.hitting_rolls_faced,
            f64::from(b.hit_pips_faced) / 36.0,
        );

        if !self.move_deltas.is_empty() {
            let _ = writeln!(
                out,
                "Move Deltas (authoritative before -> after; opp_shots_against_you = opponent's hitting rolls against YOUR blots):"
            );
            for md in &self.move_deltas {
                let d = &md.delta;
                let prime_after = fmt_prime_with_opp_behind(
                    d.longest_prime_after,
                    d.after_prime_range,
                    &d.after_prime_blocks_opp_points,
                );
                let exposures = fmt_blot_exposures(&d.after_blot_exposures);
                let stacks = if d.after_stacks_4plus.is_empty() {
                    "none".to_owned()
                } else {
                    fmt_points(&d.after_stacks_4plus)
                };
                let bar_entry_str = match &d.opp_bar_entry_after {
                    Some(be) => {
                        let dbl = be
                            .double_entry_rolls
                            .map_or_else(String::new, |r| format!(", enter both {r}/36"));
                        format!(
                            " | opp_bar_entry={}/36 (dance {}/36, open home pts {:?}{dbl})",
                            be.entering_rolls, be.dancing_rolls, be.open_home_points
                        )
                    }
                    None => String::new(),
                };
                let _ = writeln!(
                    out,
                    "  - [{}] `{}`: after pips Player {} vs Opponent {} (diff {:+}, Player is {}) | checkers_moved={} | borne_off={} | hits={:?} | made={:?} | broken={:?} | after_player_points=[{}] | blots_after={:?} (delta {:+}; {}) | opp_shots_against_you={}/36{} | prime={} | home_pts={} of 6 ({:?}) | stacks_4plus=[{}] | contact_after={}",
                    md.label,
                    d.notation,
                    d.after_player_pips,
                    d.after_opponent_pips,
                    d.after_pip_diff,
                    d.after_race_status,
                    d.checkers_moved,
                    d.borne_off_count,
                    d.hits_opponent_on,
                    d.points_made,
                    d.points_broken,
                    fmt_points(&d.after_player_points),
                    d.blots_after,
                    d.blots_delta,
                    exposures,
                    d.hitting_rolls_faced_after,
                    bar_entry_str,
                    prime_after,
                    d.home_points_made_after,
                    d.after_home_points_list,
                    stacks,
                    d.contact_after,
                );
            }
        }
        let _ = writeln!(out, "[/CANONICAL_FACTS]");
        out
    }
}

fn longest_prime_span(local: &[i32; 26]) -> (i32, Option<[i32; 2]>) {
    let mut best_len = 0i32;
    let mut best_range = None;
    let mut cur_len = 0i32;
    let mut cur_start = 0i32;
    for (p, &count) in local.iter().enumerate().take(25).skip(1) {
        if count >= 2 {
            if cur_len == 0 {
                cur_start = p as i32;
            }
            cur_len += 1;
            if cur_len > best_len {
                best_len = cur_len;
                best_range = Some([cur_start, p as i32]);
            }
        } else {
            cur_len = 0;
        }
    }
    (best_len, best_range)
}

fn opponent_longest_prime_span(local: &[i32; 26]) -> (i32, Option<[i32; 2]>) {
    let mut best_len = 0i32;
    let mut best_range = None;
    let mut cur_len = 0i32;
    let mut cur_start = 0i32;
    for (p, &count) in local.iter().enumerate().take(25).skip(1) {
        if count <= -2 {
            if cur_len == 0 {
                cur_start = p as i32;
            }
            cur_len += 1;
            if cur_len > best_len {
                best_len = cur_len;
                best_range = Some([cur_start, p as i32]);
            }
        } else {
            cur_len = 0;
        }
    }
    (best_len, best_range)
}

/// Opponent positions (`0` = bar, `1..prime_lo`) sitting behind the player's prime.
/// Because the opponent moves `0 (bar) -> 1 -> 24`, only checkers with `q < prime_lo` are behind `[prime_lo..=prime_hi]`.
/// Being behind a short prime does not trap them, see [`TRAPPING_PRIME_MIN_LEN`].
fn opponent_points_behind_prime(
    local: &[i32; 26],
    prime_len: i32,
    prime_range: Option<[i32; 2]>,
) -> Vec<i32> {
    let Some([lo, _hi]) = prime_range else {
        return Vec::new();
    };
    if prime_len < 2 {
        return Vec::new();
    }
    let mut behind = Vec::new();
    if local[0] < 0 {
        behind.push(0);
    }
    for (q, &count) in local.iter().enumerate().take(lo as usize).skip(1) {
        if count < 0 {
            behind.push(q as i32);
        }
    }
    behind
}

/// Exact bar-entry roll math when the opponent has 1+ checkers on the bar (`local[0] < 0`).
fn compute_opp_bar_entry(local: &[i32; 26]) -> Option<BarEntryFacts> {
    let opp_bar = (-local[0]).max(0);
    if opp_bar == 0 {
        return None;
    }
    let open_home_points: Vec<i32> = (1..=6usize)
        .filter(|&p| local[p] < 2)
        .map(|p| p as i32)
        .collect();
    let open = open_home_points.len() as i32;
    let closed = 6 - open;
    let dancing_rolls = closed * closed;
    let entering_rolls = 36 - dancing_rolls;
    let double_entry_rolls = (opp_bar >= 2).then_some(open * open);
    Some(BarEntryFacts {
        opponent_on_bar: opp_bar,
        open_home_points,
        entering_rolls,
        dancing_rolls,
        double_entry_rolls,
    })
}

fn fmt_prime_with_opp_behind(len: i32, range: Option<[i32; 2]>, behind: &[i32]) -> String {
    match range {
        Some([lo, hi]) if len >= 2 => {
            if behind.is_empty() {
                format!("{len} ({lo}-{hi}, no opp behind it)")
            } else {
                let pts = behind
                    .iter()
                    .map(|&q| {
                        if q == 0 {
                            "bar".to_owned()
                        } else {
                            q.to_string()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                let relation = if len >= TRAPPING_PRIME_MIN_LEN {
                    "trapping"
                } else {
                    "in front of"
                };
                format!("{len} ({lo}-{hi}, {relation} opp on [{pts}])")
            }
        }
        _ => len.to_string(),
    }
}

fn fmt_cube_stakes(mc: &MatchContextFacts, b: &PositionSnapshotFacts) -> String {
    let mut notes = Vec::new();
    let p_g_ok = b.opponent_borne_off == 0;
    let o_g_ok = b.player_borne_off == 0;
    let cv = mc.cube_value;

    if mc.cube_single_wins_match_player && mc.cube_single_wins_match_opponent {
        notes.push(format!("{cv}-cube single win WINS MATCH for either side"));
    } else {
        if mc.cube_single_wins_match_player {
            notes.push(format!(
                "{cv}-cube single win ({cv} pts) WINS MATCH for player"
            ));
        } else if p_g_ok && mc.cube_gammon_wins_match_player {
            notes.push(format!(
                "{cv}-cube gammon ({} pts) WINS MATCH for player",
                cv * 2
            ));
        } else if p_g_ok && mc.cube_bg_wins_match_player {
            notes.push(format!(
                "{cv}-cube backgammon ({} pts) WINS MATCH for player",
                cv * 3
            ));
        }

        if mc.cube_single_wins_match_opponent {
            notes.push(format!(
                "{cv}-cube single win ({cv} pts) WINS MATCH for opponent"
            ));
        } else if o_g_ok && mc.cube_gammon_wins_match_opponent {
            notes.push(format!(
                "{cv}-cube gammon ({} pts) WINS MATCH for opponent",
                cv * 2
            ));
        } else if o_g_ok && mc.cube_bg_wins_match_opponent {
            notes.push(format!(
                "{cv}-cube backgammon ({} pts) WINS MATCH for opponent",
                cv * 3
            ));
        }
    }

    if notes.is_empty() {
        String::new()
    } else {
        format!(" | Cube stakes: {}", notes.join("; "))
    }
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn fmt_points(points: &[PointOccupancy]) -> String {
    if points.is_empty() {
        return "none".into();
    }
    points
        .iter()
        .map(|p| format!("{}-pt: {}", p.point, p.checkers))
        .collect::<Vec<_>>()
        .join(", ")
}

fn fmt_blot_exposures(exposures: &[BlotExposure]) -> String {
    if exposures.is_empty() {
        return "no blots".into();
    }
    exposures
        .iter()
        .map(|ex| {
            if ex.opponent_shooters_behind.is_empty() {
                format!("blot {}: UNHITTABLE (all opp checkers past)", ex.blot_point)
            } else {
                let pts = ex
                    .opponent_shooters_behind
                    .iter()
                    .map(|&q| {
                        if q == 0 {
                            "bar".to_owned()
                        } else {
                            q.to_string()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                format!("blot {}: opp behind [{pts}]", ex.blot_point)
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn fmt_opt_i32(value: Option<i32>) -> String {
    value.map_or_else(|| "n/a".into(), |v| v.to_string())
}

fn fmt_opt_f64(value: Option<f64>) -> String {
    value.map_or_else(|| "n/a".into(), |v| format!("{v:.3}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backgammon::initial_board;

    #[test]
    fn opening_position_is_symmetric_for_white_and_black() {
        let board = initial_board();
        let white = build_from_absolute(
            &board,
            0,
            Some([3, 1]),
            MatchContextInput {
                match_length: 7,
                away_player: Some(7),
                away_opponent: Some(7),
                crawford: false,
                cube_value: 1,
                cube_owner_relative: 0,
            },
            None,
            &[("best", "8/5 6/5"), ("contrast", "13/10 24/23")],
        )
        .unwrap();
        let black = build_from_absolute(
            &board,
            1,
            Some([3, 1]),
            MatchContextInput {
                match_length: 7,
                away_player: Some(7),
                away_opponent: Some(7),
                crawford: false,
                cube_value: 1,
                cube_owner_relative: 0,
            },
            None,
            &[("best", "8/5 6/5"), ("contrast", "13/10 24/23")],
        )
        .unwrap();

        assert_eq!(white.before, black.before);
        assert_eq!(white.before.player_pips, 167);
        assert_eq!(white.before.opponent_pips, 167);
        assert_eq!(white.before.pip_diff, 0);
        assert_eq!(white.before.race_status, "tied");
        assert_eq!(white.move_deltas.len(), 2);
        assert_eq!(white.move_deltas[0].delta.points_made, vec![5]);
        assert_eq!(white.move_deltas[0].delta.after_player_pips, 163);
        assert_eq!(
            white.move_deltas[0].delta.after_race_status,
            "ahead by 4 pips"
        );
    }

    #[test]
    fn black_perspective_flips_pips_and_detects_hit_and_race_ahead() {
        // White has 15 checkers deep on 24..20 (high pips), Black has checkers close to bearing off (low pips).
        let mut abs = [0i32; 26];
        abs[24] = 5;
        abs[20] = 5;
        abs[13] = 4;
        abs[21] = 1; // White blot on absolute 21 == Black's 4-point!
        // Black moves 1 -> 24 in absolute coords; home board is 19..24 (Black's 6..1 points).
        abs[18] = -2; // Black's 7-point
        abs[19] = -5; // Black's 6-point
        abs[20] = 5; // keep White's 5 checkers on 20
        abs[22] = -4; // Black's 3-point
        abs[23] = -4; // Black's 2-point

        let facts = build_from_absolute(
            &abs,
            1,
            Some([3, 2]),
            MatchContextInput {
                match_length: 5,
                away_player: Some(1),
                away_opponent: Some(1),
                crawford: false,
                cube_value: 1,
                cube_owner_relative: 0,
            },
            Some(GameContextFacts {
                game_no: Some(3),
                decision_no: Some(12),
                checker_no: Some(11),
                previous_cube_action: None,
            }),
            &[("best", "7/4* 6/4")],
        )
        .unwrap();

        assert!(facts.before.player_pips < facts.before.opponent_pips);
        assert!(facts.before.pip_diff < 0);
        assert!(facts.before.race_status.starts_with("ahead by "));
        assert_eq!(facts.match_context.gammon_value_player, Some(0.0));
        assert_eq!(facts.match_context.gammon_value_opponent, Some(0.0));
        assert!(facts.match_context.dead_cube);

        assert_eq!(facts.move_deltas.len(), 1);
        let d = &facts.move_deltas[0].delta;
        assert_eq!(d.hits_opponent_on, vec![4]);
        assert_eq!(d.points_made, vec![4]);
        assert_eq!(d.opponent_on_bar_after, 1);

        let rendered = facts.render_canonical_block();
        assert!(rendered.contains("[CANONICAL_FACTS v1.3]"));
        assert!(rendered.contains("Player is ahead by"));
        assert!(rendered.contains("`7/4* 6/4`"));
        assert!(rendered.contains("after_player_points=["));
        assert!(rendered.contains("checkers_moved=2"));
        assert!(!rendered.contains("XGID="));
    }

    #[test]
    fn crawford_and_money_match_context_compute_kazaross_gammon_values() {
        let money = build_match_context(MatchContextInput {
            match_length: 0,
            away_player: None,
            away_opponent: None,
            crawford: false,
            cube_value: 1,
            cube_owner_relative: 0,
        });
        assert!(money.is_money_game);
        assert_eq!(money.gammon_value_player, Some(0.5));
        assert_eq!(money.gammon_value_opponent, Some(0.5));
        assert!(!money.dead_cube);

        let two_away = build_match_context(MatchContextInput {
            match_length: 5,
            away_player: Some(2),
            away_opponent: Some(2),
            crawford: false,
            cube_value: 1,
            cube_owner_relative: 0,
        });
        // 2-away/2-away Kazaross-XG2 gammon value at cube=1 is symmetric and strongly elevated (> 0.8).
        assert_eq!(two_away.gammon_value_player, two_away.gammon_value_opponent);
        assert!(two_away.gammon_value_player.unwrap() > 0.8);

        let crawford = build_match_context(MatchContextInput {
            match_length: 7,
            away_player: Some(1),
            away_opponent: Some(3),
            crawford: true,
            cube_value: 1,
            cube_owner_relative: 0,
        });
        assert!(crawford.crawford);
        assert!(crawford.dead_cube);
        assert_eq!(crawford.score_situation, "crawford");
    }

    #[test]
    fn move_delta_detects_hit_and_run_plays() {
        // Player has checkers on 6 and 1; opponent has a blot on 2.
        // Playing 6/2* 2/1 hits on 2 and continues to 1, leaving point 2 empty (0) instead of > 0.
        let mut local = [0i32; 26];
        local[6] = 4;
        local[5] = 4;
        local[4] = 4;
        local[3] = 2;
        local[1] = 1;
        local[2] = -1;
        local[19] = -5;
        local[20] = -5;
        local[21] = -4;

        let delta = move_delta_from_local(&local, [4, 1], "6/2* 2/1").unwrap();
        assert_eq!(delta.hits_opponent_on, vec![2]);
        assert_eq!(delta.opponent_on_bar_after, 1);
        assert_eq!(delta.points_made, vec![1]);
        assert_eq!(delta.checkers_moved, 1);
        assert_eq!(delta.after_prime_range, Some([3, 6]));
    }

    #[test]
    fn facts_v1_1_marks_unhittable_blots_and_impossible_gammons() {
        // Player already bore off 1 checker; opponent has all checkers on 11+ (already past 5-pt).
        let mut local = [0i32; 26];
        local[6] = 5;
        local[8] = 3;
        local[13] = 3;
        local[22] = 2;
        local[24] = 1; // 14 checkers on board -> 1 borne off
        local[11] = -3;
        local[12] = -4;
        local[19] = -4;
        local[20] = -4; // 15 opp checkers, none behind 10

        let facts = build_from_local(
            &local,
            Some([6, 1]),
            MatchContextInput {
                match_length: 13,
                away_player: Some(9),
                away_opponent: Some(3),
                crawford: false,
                cube_value: 2,
                cube_owner_relative: -1,
            },
            None,
            &[("target_best", "22/16 6/5")],
        )
        .unwrap();

        let d = &facts.move_deltas[0].delta;
        assert_eq!(d.checkers_moved, 2);
        let blot5 = d
            .after_blot_exposures
            .iter()
            .find(|e| e.blot_point == 5)
            .unwrap();
        assert!(blot5.opponent_shooters_behind.is_empty());

        let rendered = facts.render_canonical_block();
        assert!(rendered.contains("non-double, 2 dice, 7 pips total, moves 1-2 checkers"));
        assert!(rendered.contains("IMPOSSIBLE (player already bore off)"));
        assert!(rendered.contains("blot 5: UNHITTABLE (all opp checkers past)"));
    }

    #[test]
    fn facts_compute_prime_bar_entry_cube_stakes_and_opp_prime() {
        // Pos 17-like prime + opp prime with blot hole on 21 + 8-cube match-winning gammon.
        let mut local = [0i32; 26];
        local[16] = 3;
        local[13] = 2;
        local[11] = 2;
        local[8] = 3;
        local[6] = 3;
        local[4] = 2; // 15 player checkers
        local[22] = -2;
        local[21] = -1; // blot breaks 19-22 into 2-prime (19-20)
        local[20] = -2;
        local[19] = -2;
        local[12] = -4;
        local[5] = -2;
        local[3] = -1;
        local[0] = -1; // 1 opp on bar -> 15 opp checkers

        let facts = build_from_local(
            &local,
            Some([4, 4]),
            MatchContextInput {
                match_length: 13,
                away_player: Some(12),
                away_opponent: Some(12),
                crawford: false,
                cube_value: 8,
                cube_owner_relative: -1,
            },
            None,
            &[("target_best", "13/9(2) 11/7(2)")],
        )
        .unwrap();

        // Opponent home board is [19, 20, 22] (NOT 21), opponent prime is 2 (19-20)
        assert_eq!(facts.before.opponent_home_points_list, vec![19, 20, 22]);
        assert_eq!(facts.before.opponent_longest_prime, 2);
        assert_eq!(facts.before.opponent_longest_prime_range, Some([19, 20]));

        // Match-winning cube stakes: 8-cube gammon (16 pts) wins 12a-12a for both sides
        assert!(facts.match_context.cube_gammon_wins_match_player);
        assert!(facts.match_context.cube_gammon_wins_match_opponent);
        assert!(!facts.match_context.cube_single_wins_match_player);

        // After 13/9(2) 11/7(2), player builds 4-prime (6-9) in front of opp on bar (0), 3, 5 (NOT 12 or 19+)
        let d = &facts.move_deltas[0].delta;
        assert_eq!(d.after_prime_range, Some([6, 9]));
        assert_eq!(d.after_prime_blocks_opp_points, vec![0, 3, 5]);

        // Opponent on bar against 2 made home points (4, 6) -> 4 open points [1,2,3,5], dance 4/36, enter 32/36
        let be = d.opp_bar_entry_after.as_ref().unwrap();
        assert_eq!(be.opponent_on_bar, 1);
        assert_eq!(be.open_home_points, vec![1, 2, 3, 5]);
        assert_eq!(be.dancing_rolls, 4);
        assert_eq!(be.entering_rolls, 32);
        assert_eq!(be.double_entry_rolls, None);

        let rendered = facts.render_canonical_block();
        assert!(rendered.contains("Cube stakes: 8-cube gammon (16 pts) WINS MATCH for player"));
        assert!(rendered.contains("opp_home_points=3 of 6 ([19, 20, 22])"));
        assert!(rendered.contains("opp_longest_prime=2 (19-20)"));
        assert!(rendered.contains("prime=4 (6-9, in front of opp on [bar,3,5])"));
        assert!(rendered.contains("opp_bar_entry=32/36 (dance 4/36, open home pts [1, 2, 3, 5])"));
    }

    #[test]
    fn only_long_primes_are_described_as_trapping() {
        let behind = [0, 5];
        assert_eq!(fmt_prime_with_opp_behind(1, Some([6, 6]), &behind), "1");
        for (hi, expected) in [
            (7, "2 (6-7, in front of opp on [bar,5])"),
            (8, "3 (6-8, in front of opp on [bar,5])"),
            (9, "4 (6-9, in front of opp on [bar,5])"),
            (10, "5 (6-10, trapping opp on [bar,5])"),
            (11, "6 (6-11, trapping opp on [bar,5])"),
        ] {
            assert_eq!(
                fmt_prime_with_opp_behind(hi - 5, Some([6, hi]), &behind),
                expected
            );
        }
        assert_eq!(
            fmt_prime_with_opp_behind(5, Some([6, 10]), &[]),
            "5 (6-10, no opp behind it)"
        );
    }

    #[test]
    fn facts_v1_2_computes_double_bar_entry_rolls_and_5_point_board() {
        // 5-point home board (2-6 made, only 1-pt open) with 2 opponent checkers on bar -> 11/36 enter, 25/36 dance, 1/36 enter both.
        let mut local = [0i32; 26];
        local[6] = 3;
        local[5] = 3;
        local[4] = 3;
        local[3] = 3;
        local[2] = 3;
        local[0] = -2;
        local[19] = -5;
        local[20] = -5;
        local[21] = -3;

        let be = compute_opp_bar_entry(&local).unwrap();
        assert_eq!(be.open_home_points, vec![1]);
        assert_eq!(be.entering_rolls, 11);
        assert_eq!(be.dancing_rolls, 25);
        assert_eq!(be.double_entry_rolls, Some(1));
    }

    #[test]
    fn crawford_game_gammon_values_use_post_crawford_successor_scores() {
        let context = |away_player, away_opponent, crawford| {
            build_match_context(MatchContextInput {
                match_length: 7,
                away_player: Some(away_player),
                away_opponent: Some(away_opponent),
                crawford,
                cube_value: 1,
                cube_owner_relative: 0,
            })
        };
        let crawford = |away_player, away_opponent| context(away_player, away_opponent, true);
        // Trailer 3-away: a single win reaches 2-away vs 1-away post-Crawford
        // (MWC 0.48803), a gammon reaches DMP (0.5), so gammons are nearly
        // worthless. Crawford-game equities would report about 0.55.
        let trailer = crawford(3, 1);
        assert!(!trailer.post_crawford);
        assert_eq!(trailer.gammon_value_player, Some(0.025));
        assert_eq!(trailer.gammon_value_opponent, Some(0.0));

        // The same facts from the leader's side mirror the trailer's.
        let leader = crawford(1, 3);
        assert_eq!(leader.gammon_value_player, Some(0.0));
        assert_eq!(leader.gammon_value_opponent, Some(0.025));

        // Each Crawford score must match the post-Crawford game that follows it,
        // which is what the successor states of this game are.
        for trailer_away in 2..=7 {
            let during = crawford(trailer_away, 1);
            let after = context(trailer_away, 1, false);
            assert!(after.post_crawford);
            assert_eq!(
                during.gammon_value_player, after.gammon_value_player,
                "{trailer_away}-away trailer"
            );
            assert_eq!(
                during.gammon_value_opponent, after.gammon_value_opponent,
                "{trailer_away}-away trailer"
            );
        }
    }
}
