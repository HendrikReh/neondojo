//! Player statistics and insights on the SQLite library.
//!
//! Every query starts from the CTE `scoped`: one row per match of the
//! player's scope in the time window, with the player's side, the names of
//! both sides as the decision index stores them, and the recorded winner.
//! Decisions are read from the decision index of those matches by name, so
//! the player's own decisions and the opponent's are told apart per match.
use super::{
    AnalysisSourceMix, CategoryInsight, CubeStageBreakdown, CubeStageCount, CubeTendency,
    DicePhase, DicePhaseStats, DiceStats, InsightCategory, InsightFocus, InsightPlayer,
    LengthStats, LuckPoint, LuckStats, MAX_RIVALS, MIN_TREND_MATCHES, MatchFormatFilter,
    MatchOutcome, MatchRecord, NoteInsight, PlayerInsights, PlayerStats, PlayerStatsQuery,
    RECENT_RESULTS, Rate, RivalStats, RollCounts, ScoreSituation, ScoreSituationInsight,
    SkillVsLuckPoint, SkillVsLuckStats, ThemeInsight, impact, luck,
};
use crate::{
    api::{ApiError, ApiResult},
    backgammon::board::has_contact,
    checker_themes::{CheckerTheme, CoachNote},
    configuration::ErrorThresholds,
    domain_error::DomainError,
    player_directory::sqlite::DISPLAY_NAME,
    recurring_mistakes::{MistakeKind, sqlite as decision_index},
    sqlite_store::{
        Store,
        codec::{Board, Id, Json},
    },
};
use rusqlite::{Connection, OptionalExtension, ToSql, params_from_iter};
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

/// The played date a match counts on: its played date, or the local date it
/// was imported, as the decision index stores it.
const PLAYED: &str =
    "coalesce(m.played_on, date(m.created_at / 1000000, 'unixepoch', 'localtime'))";

/// The CTEs `player_sides` and `scoped`. Binds `?1` (the profile or virtual
/// profile id), `?2` (the first played date or NULL), `?3` (database id or NULL),
/// `?4` (exact match length or NULL), and `?5` (last_n_matches limit or NULL).
pub(crate) fn scope_sql(query: &PlayerStatsQuery) -> String {
    let virtual_profile = matches!(query.player, InsightPlayer::Virtual(_));
    let sides = crate::player_scope::sqlite::sides(virtual_profile, query.independent_only);
    let profile_clause = query
        .rating_profile
        .map(crate::databases::rating_profile_clause)
        .unwrap_or_default();
    let format_clause = match query.format {
        MatchFormatFilter::All => "AND (?4 IS NULL OR 1 = 1)",
        MatchFormatFilter::MatchPlay => "AND m.match_length > 0 AND ?4 IS NULL",
        MatchFormatFilter::Money => "AND m.match_length = 0 AND ?4 IS NULL",
        MatchFormatFilter::ExactLength(_) => "AND m.match_length = ?4",
    };
    // UUID::simple() is a fixed-width hex value matching the SQLite Id codec.
    let rival = query.opponent.map_or_else(String::new, |id| {
        format!(
            "AND x.sides = 1 AND EXISTS (SELECT 1 FROM match_players mp
         JOIN player_aliases a ON a.id = mp.alias_id WHERE mp.match_id = m.id
         AND mp.side = 1 - x.side AND a.profile_id = x'{}')",
            id.simple()
        )
    });
    let after = query
        .added_after
        .map_or_else(String::new, |stamp| format!("AND m.created_at > {stamp}"));
    let limit_clause = if query.last_n_matches.is_some() && query.previous_window {
        "ORDER BY played DESC, m.created_at DESC, m.id LIMIT ?5 OFFSET ?5"
    } else if query.last_n_matches.is_some() {
        "ORDER BY played DESC, m.created_at DESC, m.id LIMIT ?5"
    } else {
        "AND (?5 IS NULL OR 1 = 1)"
    };
    format!(
        "player_sides AS ({sides}),
         scoped_sides AS (
             SELECT match_id AS id, min(side) AS side, count(DISTINCT side) AS sides
             FROM player_sides GROUP BY match_id
         ),
         scoped AS MATERIALIZED (
             SELECT m.id, x.side, x.sides, m.match_length, m.source_revision, m.created_at,
                 {PLAYED} AS played,
                 CASE x.side WHEN 0 THEN m.white_score ELSE m.black_score END AS own_score,
                 CASE x.side WHEN 0 THEN m.black_score ELSE m.white_score END AS other_score,
                 CASE WHEN m.result_state = 'completed' AND m.white_score IS NOT NULL
                          AND m.black_score IS NOT NULL AND m.white_score <> m.black_score
                      THEN m.white_score < m.black_score END AS winner,
                 nd_lower(trim(CASE x.side WHEN 0 THEN m.white ELSE m.black END)) AS own_name,
                 nd_lower(trim(CASE x.side WHEN 0 THEN m.black ELSE m.white END))
                     AS opponent_name,
                 CASE x.side WHEN 0 THEN m.black ELSE m.white END AS opponent_text
             FROM scoped_sides x JOIN matches m ON m.id = x.id
             WHERE NOT m.collection_only {profile_clause}
               AND (?2 IS NULL OR {PLAYED} >= ?2)
               AND (?3 IS NULL OR m.database_id = ?3)
               {format_clause} {rival} {after}
             {limit_clause}
         )"
    )
}

/// Matches against an opponent: one side in the scope, and two different
/// names the decision index can tell apart.
///
/// Every query reads the decision index one scoped match at a time through
/// its primary key. A unary `+` keeps `player_name` out of that lookup:
/// otherwise SQLite may seek the player's decisions across the whole library
/// once per match.
pub(crate) const VERSUS: &str = "s.sides = 1 AND s.own_name <> s.opponent_name";

pub(crate) struct ScopeParams {
    id: Id,
    since: Option<String>,
    database_id: Option<Id>,
    exact_length: Option<i64>,
    last_n: Option<i64>,
}

impl ScopeParams {
    pub(crate) fn from_query(query: &PlayerStatsQuery) -> Self {
        let id = match query.player {
            InsightPlayer::Profile(id) | InsightPlayer::Virtual(id) => id,
        };
        let exact_length = match query.format {
            MatchFormatFilter::ExactLength(len) => Some(i64::from(len)),
            _ => None,
        };
        let last_n = query
            .last_n_matches
            .map(|n| i64::try_from(n).unwrap_or(i64::MAX));
        Self {
            id: Id(id),
            since: query.since.map(|date| date.to_string()),
            database_id: query.database_id.map(Id),
            exact_length,
            last_n,
        }
    }

    pub(crate) fn values(&self) -> [&dyn ToSql; 5] {
        [
            &self.id,
            &self.since,
            &self.database_id,
            &self.exact_length,
            &self.last_n,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnalysisSource {
    Native,
    Imported,
}

fn parse_analysis_source(fingerprint: Option<&str>) -> Option<AnalysisSource> {
    match fingerprint?.split('|').nth(2)? {
        "native" => Some(AnalysisSource::Native),
        "imported" => Some(AnalysisSource::Imported),
        _ => None,
    }
}

impl AnalysisSourceMix {
    fn add(&mut self, source: Option<AnalysisSource>) {
        match source {
            Some(AnalysisSource::Native) => self.native_matches += 1,
            Some(AnalysisSource::Imported) => self.imported_matches += 1,
            None => {}
        }
    }
}

fn require_player(db: &Connection, player: InsightPlayer) -> Result<(), DomainError> {
    let sql = match player {
        InsightPlayer::Profile(_) => "SELECT 1 FROM player_profiles WHERE id = ?1",
        InsightPlayer::Virtual(_) => "SELECT 1 FROM virtual_player_profiles WHERE id = ?1",
    };
    let id = match player {
        InsightPlayer::Profile(id) | InsightPlayer::Virtual(id) => id,
    };
    db.query_row(sql, [Id(id)], |_| Ok(()))
        .optional()?
        .ok_or_else(|| DomainError::from(ApiError::missing()))
}

/// Apply the same profile membership, eligibility, filters and last-N order
/// before checking index fingerprints as when reading the report.
pub(crate) async fn refresh(library: &Store, query: PlayerStatsQuery) -> Result<(), DomainError> {
    let stale = library
        .read(move |db| -> Result<_, DomainError> {
            require_player(db, query.player)?;
            let sql = decision_index::report_candidates_sql(&scope_sql(&query));
            let scope = ScopeParams::from_query(&query);
            Ok(decision_index::stale_matches(
                db,
                &sql,
                params_from_iter(scope.values()),
            )?)
        })
        .await?;
    decision_index::publish_stale(library, stale).await?;
    Ok(())
}

/// One match of the scope.
struct MatchRow {
    id: Uuid,
    sides: i64,
    match_length: i32,
    outcome: MatchOutcome,
    opponent_profile: Option<Uuid>,
    opponent_name: String,
    score: Option<[i32; 2]>,
    analysis_source: Option<AnalysisSource>,
}

fn match_rows_sql(query: &PlayerStatsQuery) -> String {
    format!(
        "WITH {} SELECT s.id, s.sides, s.match_length,
             CASE WHEN s.sides <> 1 OR s.winner IS NULL THEN NULL ELSE s.winner = s.side END,
             a.profile_id,
             coalesce((SELECT {DISPLAY_NAME} FROM player_profiles p WHERE p.id = a.profile_id),
                 trim(s.opponent_text)),
             dim.fingerprint, s.own_score, s.other_score
         FROM scoped s
         LEFT JOIN match_players mp ON mp.match_id = s.id AND mp.side = 1 - s.side
         LEFT JOIN player_aliases a ON a.id = mp.alias_id
         LEFT JOIN decision_index_matches dim ON dim.match_id = s.id
         ORDER BY s.played DESC, s.created_at DESC, s.id",
        scope_sql(query)
    )
}

/// The scope's matches, latest first.
fn match_rows(db: &Connection, query: &PlayerStatsQuery) -> rusqlite::Result<Vec<MatchRow>> {
    let scope = ScopeParams::from_query(query);
    db.prepare(&match_rows_sql(query))?
        .query_map(params_from_iter(scope.values()), |row| {
            let fingerprint: Option<String> = row.get(6)?;
            Ok(MatchRow {
                id: row.get::<_, Id>(0)?.0,
                sides: row.get(1)?,
                match_length: row.get(2)?,
                outcome: match row.get::<_, Option<bool>>(3)? {
                    Some(true) => MatchOutcome::Win,
                    Some(false) => MatchOutcome::Loss,
                    None => MatchOutcome::Undecided,
                },
                opponent_profile: row.get::<_, Option<Id>>(4)?.map(|id| id.0),
                opponent_name: row.get(5)?,
                score: row
                    .get::<_, Option<i32>>(7)?
                    .zip(row.get(8)?)
                    .map(|(a, b)| [a, b]),
                analysis_source: parse_analysis_source(fingerprint.as_deref()),
            })
        })?
        .collect()
}

impl MatchRecord {
    fn add(&mut self, outcome: MatchOutcome) {
        self.matches += 1;
        match outcome {
            MatchOutcome::Win => self.wins += 1,
            MatchOutcome::Loss => self.losses += 1,
            MatchOutcome::Undecided => {}
        }
    }
}

/// Decision totals of one match for the player (`own`) and the opponent.
#[derive(Default)]
struct MatchRates {
    own: [Rate; 2],
    opponent: [Rate; 2],
}

const CHECKER: usize = 0;
const CUBE: usize = 1;

fn sum(rates: &[Rate; 2]) -> Rate {
    Rate {
        decisions: rates[CHECKER].decisions + rates[CUBE].decisions,
        loss: rates[CHECKER].loss + rates[CUBE].loss,
    }
}

fn match_rates_sql(query: &PlayerStatsQuery) -> String {
    format!(
        "WITH {} SELECT s.id, d.player_name = s.own_name, d.question_kind = 'checker',
             count(*), sum(d.equity_loss)
         FROM scoped s JOIN decision_index d ON d.match_id = s.id
         WHERE {VERSUS} AND +d.player_name IN (s.own_name, s.opponent_name)
         GROUP BY 1, 2, 3",
        scope_sql(query)
    )
}

/// Checker and cube totals per match of the scope, for both sides.
fn match_rates(
    db: &Connection,
    query: &PlayerStatsQuery,
) -> rusqlite::Result<HashMap<Uuid, MatchRates>> {
    let scope = ScopeParams::from_query(query);
    let mut rates: HashMap<Uuid, MatchRates> = HashMap::new();
    let mut statement = db.prepare(&match_rates_sql(query))?;
    let mut rows = statement.query(params_from_iter(scope.values()))?;
    while let Some(row) = rows.next()? {
        let entry = rates.entry(row.get::<_, Id>(0)?.0).or_default();
        let side = if row.get::<_, bool>(1)? {
            &mut entry.own
        } else {
            &mut entry.opponent
        };
        let kind = if row.get::<_, bool>(2)? {
            CHECKER
        } else {
            CUBE
        };
        side[kind] = Rate {
            decisions: usize::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
            loss: row.get(4)?,
        };
    }
    Ok(rates)
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    Some(if values.len() % 2 == 1 {
        values[middle]
    } else {
        (values[middle - 1] + values[middle]) / 2.0
    })
}

fn lengths(matches: &[MatchRow], rates: &HashMap<Uuid, MatchRates>) -> Vec<LengthStats> {
    #[derive(Default)]
    struct Acc {
        record: MatchRecord,
        all: Vec<f64>,
        checker: Vec<f64>,
        cube: Vec<f64>,
    }
    let mut by_length: BTreeMap<i32, Acc> = BTreeMap::new();
    for row in matches {
        let acc = by_length.entry(row.match_length).or_default();
        acc.record.add(row.outcome);
        if let Some(match_rates) = rates.get(&row.id) {
            acc.all.extend(sum(&match_rates.own).value());
            acc.checker.extend(match_rates.own[CHECKER].value());
            acc.cube.extend(match_rates.own[CUBE].value());
        }
    }
    by_length
        .into_iter()
        .map(|(match_length, acc)| LengthStats {
            match_length,
            record: acc.record,
            analysed_matches: acc.all.len(),
            median_rate: median(acc.all),
            median_checker_rate: median(acc.checker),
            median_cube_rate: median(acc.cube),
        })
        .collect()
}

fn rivals(
    matches: &[MatchRow],
    rates: &HashMap<Uuid, MatchRates>,
    luck: &LuckStats,
    all: bool,
) -> Vec<RivalStats> {
    let luck_by_match: HashMap<Uuid, f64> = luck
        .points
        .iter()
        .map(|point| (point.match_id, point.net()))
        .collect();
    struct Acc {
        profile_id: Option<Uuid>,
        name: String,
        record: MatchRecord,
        analysed_matches: usize,
        own: Rate,
        own_checker: Rate,
        own_cube: Rate,
        opponent: Rate,
        luck_sum: f64,
        luck_matches: usize,
        recent: Vec<MatchOutcome>,
    }
    let mut rivals: HashMap<super::RivalKey, Acc> = HashMap::new();
    // Latest matches come first, so the first results seen are the recent ones.
    for row in matches.iter().filter(|row| row.sides == 1) {
        let key = super::rival_key(row.opponent_profile, &row.opponent_name);
        let acc = rivals.entry(key).or_insert_with(|| Acc {
            profile_id: row.opponent_profile,
            name: row.opponent_name.clone(),
            record: MatchRecord::default(),
            analysed_matches: 0,
            own: Rate::default(),
            own_checker: Rate::default(),
            own_cube: Rate::default(),
            opponent: Rate::default(),
            luck_sum: 0.0,
            luck_matches: 0,
            recent: Vec::new(),
        });
        acc.record.add(row.outcome);
        if acc.recent.len() < RECENT_RESULTS {
            acc.recent.push(row.outcome);
        }
        if let Some(match_rates) = rates.get(&row.id) {
            let (own, opponent) = (sum(&match_rates.own), sum(&match_rates.opponent));
            if own.decisions > 0 {
                acc.analysed_matches += 1;
            }
            add_rate(&mut acc.own, own.decisions, own.loss);
            add_rate(
                &mut acc.own_checker,
                match_rates.own[CHECKER].decisions,
                match_rates.own[CHECKER].loss,
            );
            add_rate(
                &mut acc.own_cube,
                match_rates.own[CUBE].decisions,
                match_rates.own[CUBE].loss,
            );
            add_rate(&mut acc.opponent, opponent.decisions, opponent.loss);
        }
        if let Some(&net_luck) = luck_by_match.get(&row.id) {
            acc.luck_sum += net_luck;
            acc.luck_matches += 1;
        }
    }
    let mut rivals: Vec<RivalStats> = rivals
        .into_values()
        .map(|acc| RivalStats {
            profile_id: acc.profile_id,
            name: acc.name,
            record: acc.record,
            analysed_matches: acc.analysed_matches,
            rate: acc.own.value(),
            opponent_rate: acc.opponent.value(),
            own_checker_rate: acc.own_checker.value(),
            own_cube_rate: acc.own_cube.value(),
            avg_net_luck: (acc.luck_matches > 0).then(|| acc.luck_sum / acc.luck_matches as f64),
            recent: acc.recent,
        })
        .collect();
    rivals.sort_by(|a, b| {
        b.record
            .matches
            .cmp(&a.record.matches)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.profile_id.cmp(&b.profile_id))
    });
    if !all {
        rivals.truncate(MAX_RIVALS);
    }
    rivals
}

pub(super) fn skill_vs_luck(matches: &[super::StatsMatch], luck: &LuckStats) -> SkillVsLuckStats {
    let by_id: HashMap<_, _> = matches.iter().map(|m| (m.id, m)).collect();
    let mut result = SkillVsLuckStats::default();
    for point in &luck.points {
        let Some(m) = by_id.get(&point.match_id) else {
            continue;
        };
        let (Some(own_rate), Some(opponent_rate)) = (m.own_rate, m.opponent_rate) else {
            continue;
        };
        let outcome = m.outcome;
        result.paired_matches += 1;
        if own_rate < opponent_rate {
            result.outplayed_matches += 1;
        }
        if outcome == MatchOutcome::Win {
            result.won_matches += 1;
        }
        result.points.push(SkillVsLuckPoint {
            match_id: point.match_id,
            outcome,
            own_rate,
            opponent_rate,
            net_luck: point.net(),
        });
    }
    result
}

fn dice_sql(query: &PlayerStatsQuery) -> String {
    format!(
        "WITH {} SELECT p.match_uuid, p.game_no, s.side, p.player, p.die1, p.die2, p.board
         FROM scoped s JOIN positions p ON p.match_uuid = s.id
         WHERE s.sides = 1
         ORDER BY p.match_uuid, p.game_no, p.ordinal",
        scope_sql(query)
    )
}

/// Roll counts per phase from the recorded plays of the scope's matches
/// against an opponent.
fn dice(db: &Connection, query: &PlayerStatsQuery) -> rusqlite::Result<DiceStats> {
    let scope = ScopeParams::from_query(query);
    let mut phases =
        [DicePhase::Opening, DicePhase::Contact, DicePhase::Race].map(|phase| DicePhaseStats {
            phase,
            own: RollCounts::default(),
            opponent: RollCounts::default(),
        });
    let (mut won, mut lost) = (0, 0);
    let mut last_game: Option<(Uuid, i32)> = None;
    let mut statement = db.prepare(&dice_sql(query))?;
    let mut rows = statement.query(params_from_iter(scope.values()))?;
    while let Some(row) = rows.next()? {
        let match_id = row.get::<_, Id>(0)?.0;
        let game_no: i32 = row.get(1)?;
        let first = last_game != Some((match_id, game_no));
        last_game = Some((match_id, game_no));
        let side: i32 = row.get(2)?;
        let player: i32 = row.get(3)?;
        let (die1, die2): (i32, i32) = (row.get(4)?, row.get(5)?);
        let board = row.get::<_, Board>(6)?.points();
        let own = player == side;
        let phase = if first && die1 != die2 {
            if own {
                won += 1;
            } else {
                lost += 1;
            }
            DicePhase::Opening
        } else {
            let absolute: [i32; 26] = board.as_slice().try_into().unwrap_or([0; 26]);
            if has_contact(&absolute) {
                DicePhase::Contact
            } else {
                DicePhase::Race
            }
        };
        let stats = &mut phases[phase as usize];
        if own {
            stats.own.add(die1, die2);
        } else {
            stats.opponent.add(die1, die2);
        }
    }
    Ok(DiceStats {
        phases: phases.into(),
        opening_rolls_won: won,
        opening_rolls_lost: lost,
    })
}

fn luck_sql(query: &PlayerStatsQuery) -> String {
    format!(
        "WITH {} SELECT s.id, s.side, s.played, s.match_length, l.white_luck, l.black_luck,
             l.white_rolls, l.black_rolls, l.skipped_rolls, json_array_length(l.games),
             EXISTS (SELECT 1 FROM positions p WHERE p.match_uuid = s.id)
         FROM scoped s
         LEFT JOIN match_luck l ON l.match_id = s.id AND l.source_revision = s.source_revision
             AND l.method = ?6
         WHERE s.sides = 1
         ORDER BY s.played, s.created_at, s.id",
        scope_sql(query)
    )
}

/// The scope's matches against an opponent with their calculated luck.
pub(crate) fn luck_stats(db: &Connection, query: &PlayerStatsQuery) -> rusqlite::Result<LuckStats> {
    let scope = ScopeParams::from_query(query);
    let values = scope.values();
    let method: &dyn ToSql = &luck::METHOD;
    let params = [
        values[0], values[1], values[2], values[3], values[4], method,
    ];
    let mut statement = db.prepare(&luck_sql(query))?;
    let mut rows = statement.query(params_from_iter(params))?;
    let mut stats = LuckStats {
        matches: 0,
        pending: 0,
        points: Vec::new(),
        total_own_rolls: 0,
        total_opponent_rolls: 0,
        luck_per_100_rolls: None,
        method: luck::METHOD,
    };
    let mut total_net_luck = 0.0;
    while let Some(row) = rows.next()? {
        stats.matches += 1;
        let luck: Option<(f64, f64)> = row
            .get::<_, Option<f64>>(4)?
            .zip(row.get::<_, Option<f64>>(5)?);
        let Some((white, black)) = luck else {
            if row.get::<_, bool>(10)? {
                stats.pending += 1;
            }
            continue;
        };
        let side: i32 = row.get(1)?;
        let white_rolls = u32::try_from(row.get::<_, i64>(6)?).unwrap_or(0);
        let black_rolls = u32::try_from(row.get::<_, i64>(7)?).unwrap_or(0);
        let (own, opponent, own_rolls, opponent_rolls) = if side == 0 {
            (white, black, white_rolls, black_rolls)
        } else {
            (black, white, black_rolls, white_rolls)
        };
        stats.total_own_rolls += u64::from(own_rolls);
        stats.total_opponent_rolls += u64::from(opponent_rolls);
        total_net_luck += own - opponent;
        stats.points.push(LuckPoint {
            match_id: row.get::<_, Id>(0)?.0,
            played: row.get(2)?,
            match_length: row.get(3)?,
            games: usize::try_from(row.get::<_, i64>(9)?).unwrap_or(0),
            own,
            opponent,
            own_rolls,
            opponent_rolls,
            skipped_rolls: usize::try_from(row.get::<_, i64>(8)?).unwrap_or(0),
        });
    }
    let total_rolls = stats.total_own_rolls + stats.total_opponent_rolls;
    stats.luck_per_100_rolls =
        (total_rolls > 0).then(|| 100.0 * total_net_luck / total_rolls as f64);
    Ok(stats)
}

pub(super) fn stats(db: &Connection, query: PlayerStatsQuery) -> Result<PlayerStats, DomainError> {
    require_player(db, query.player)?;
    let matches = match_rows(db, &query)?;
    let rates = match_rates(db, &query)?;
    let luck = luck_stats(db, &query)?;
    let mut record = MatchRecord::default();
    let mut analysis_sources = AnalysisSourceMix::default();
    for row in &matches {
        record.add(row.outcome);
        if rates
            .get(&row.id)
            .is_some_and(|match_rates| sum(&match_rates.own).decisions > 0)
        {
            analysis_sources.add(row.analysis_source);
        }
    }
    let selection: Vec<_> = matches
        .iter()
        .map(|m| {
            let r = rates.get(&m.id);
            super::StatsMatch {
                id: m.id,
                opponent: (m.sides == 1).then(|| m.opponent_name.clone()),
                opponent_profile: m.opponent_profile,
                score: m.score,
                outcome: m.outcome,
                own_rate: r.and_then(|r| sum(&r.own).value()),
                opponent_rate: r.and_then(|r| sum(&r.opponent).value()),
            }
        })
        .collect();
    Ok(PlayerStats {
        unrated: crate::databases::scoped_unrated(db, &query)?,
        skill_vs_luck: skill_vs_luck(&selection, &luck),
        selection,
        record,
        lengths: lengths(&matches, &rates),
        rivals: rivals(&matches, &rates, &luck, query.all_rivals),
        dice: dice(db, &query)?,
        luck,
        analysis_sources,
    })
}

/// Decision totals of the scope grouped by side, chronological half, and every stored label.
struct DecisionGroup {
    own: bool,
    half: i64,
    question_kind: String,
    game_plan: String,
    opportunity: Option<String>,
    mistake_kind: String,
    theme: Option<String>,
    theme_notes: i64,
    score_situation: Option<String>,
    cube_stage: Option<String>,
    errors: usize,
    error_loss: f64,
    errors_ge_error: u64,
    blunders: u64,
    blunder_loss: f64,
    decisions: usize,
    loss: f64,
}

fn decision_groups_sql(query: &PlayerStatsQuery) -> String {
    format!(
        "WITH {},
         halves AS MATERIALIZED (
             SELECT s.id, s.own_name, s.opponent_name,
                 ntile(2) OVER (ORDER BY s.played, s.created_at, s.id) AS half
             FROM scoped s
             WHERE {VERSUS}
               AND EXISTS (SELECT 1 FROM decision_index d
                           WHERE d.match_id = s.id AND +d.player_name = s.own_name)
         )
         SELECT d.player_name = h.own_name, h.half, d.question_kind, d.game_plan,
             d.opportunity, d.mistake_kind, d.theme, d.theme_notes,
             {score}, {stage},
             count(*) FILTER (WHERE d.equity_loss > 0),
             coalesce(sum(d.equity_loss) FILTER (WHERE d.equity_loss > 0), 0.0),
             count(*) FILTER (WHERE d.equity_loss >= ?6),
             count(*) FILTER (WHERE d.equity_loss >= ?7),
             coalesce(sum(d.equity_loss) FILTER (WHERE d.equity_loss >= ?7), 0.0),
             count(*), sum(d.equity_loss)
         FROM halves h JOIN decision_index d ON d.match_id = h.id
         WHERE +d.player_name IN (h.own_name, h.opponent_name)
         GROUP BY 1, 2, 3, 4, 5, 6, 7, 8, 9, 10",
        scope_sql(query),
        score = decision_index::SCORE_SITUATION_EXPR,
        stage = decision_index::CUBE_STAGE_EXPR
    )
}

fn analysed_sql(query: &PlayerStatsQuery) -> String {
    format!(
        "WITH {} SELECT dim.fingerprint FROM scoped s
         LEFT JOIN decision_index_matches dim ON dim.match_id = s.id
         WHERE {VERSUS} AND EXISTS (SELECT 1 FROM decision_index d
             WHERE d.match_id = s.id AND +d.player_name = s.own_name)",
        scope_sql(query)
    )
}

fn decision_groups(
    db: &Connection,
    query: &PlayerStatsQuery,
    thresholds: ErrorThresholds,
) -> rusqlite::Result<(Vec<DecisionGroup>, usize, AnalysisSourceMix)> {
    let scope = ScopeParams::from_query(query);
    let base = scope.values();
    let error_threshold = thresholds.error;
    let blunder_threshold = thresholds.blunder;
    let group_params: [&dyn ToSql; 7] = [
        base[0],
        base[1],
        base[2],
        base[3],
        base[4],
        &error_threshold,
        &blunder_threshold,
    ];
    let groups = db
        .prepare(&decision_groups_sql(query))?
        .query_map(params_from_iter(group_params), |row| {
            Ok(DecisionGroup {
                own: row.get(0)?,
                half: row.get(1)?,
                question_kind: row.get(2)?,
                game_plan: row.get(3)?,
                opportunity: row.get(4)?,
                mistake_kind: row.get(5)?,
                theme: row.get(6)?,
                theme_notes: row.get(7)?,
                score_situation: row.get(8)?,
                cube_stage: row.get(9)?,
                errors: usize::try_from(row.get::<_, i64>(10)?).unwrap_or(0),
                error_loss: row.get(11)?,
                errors_ge_error: u64::try_from(row.get::<_, i64>(12)?).unwrap_or(0),
                blunders: u64::try_from(row.get::<_, i64>(13)?).unwrap_or(0),
                blunder_loss: row.get(14)?,
                decisions: usize::try_from(row.get::<_, i64>(15)?).unwrap_or(0),
                loss: row.get(16)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut analysed = 0usize;
    let mut sources = AnalysisSourceMix::default();
    let mut statement = db.prepare(&analysed_sql(query))?;
    let mut rows = statement.query(params_from_iter(base))?;
    while let Some(row) = rows.next()? {
        analysed += 1;
        let fingerprint: Option<String> = row.get(0)?;
        sources.add(parse_analysis_source(fingerprint.as_deref()));
    }
    Ok((groups, analysed, sources))
}

fn rate<K: std::hash::Hash + Eq>(map: &HashMap<(bool, K), Rate>, own: bool, key: K) -> Rate {
    map.get(&(own, key)).copied().unwrap_or_default()
}

fn add_rate(rate: &mut Rate, decisions: usize, loss: f64) {
    rate.decisions += decisions;
    rate.loss += loss;
}

#[derive(Debug, Clone, Copy, Default)]
struct SeverityTotals {
    errors_ge_error: u64,
    blunders: u64,
    blunder_loss: f64,
}

impl SeverityTotals {
    fn add_group(&mut self, group: &DecisionGroup) {
        self.errors_ge_error += group.errors_ge_error;
        self.blunders += group.blunders;
        self.blunder_loss += group.blunder_loss;
    }
}

fn cube_kind_index(kind: MistakeKind) -> Option<usize> {
    match kind {
        MistakeKind::MissedDouble => Some(0),
        MistakeKind::PrematureDouble => Some(1),
        MistakeKind::WrongTake => Some(2),
        MistakeKind::WrongPass => Some(3),
        MistakeKind::Checker | MistakeKind::UnclassifiedCube => None,
    }
}

const CUBE_KINDS: [MistakeKind; 4] = [
    MistakeKind::MissedDouble,
    MistakeKind::PrematureDouble,
    MistakeKind::WrongTake,
    MistakeKind::WrongPass,
];

fn trend_delta(analysed_matches: usize, earlier: Rate, recent: Rate) -> Option<f64> {
    if analysed_matches < MIN_TREND_MATCHES {
        return None;
    }
    Some(recent.value()? - earlier.value()?)
}

fn add_cube_stage(stage: &mut CubeStageCount, group: &DecisionGroup) {
    stage.opportunities += group.decisions;
    stage.errors += group.errors;
    stage.errors_ge_error += group.errors_ge_error;
    stage.blunders += group.blunders;
    stage.blunder_loss += group.blunder_loss;
    stage.loss += group.loss;
}

pub(super) fn insights(
    db: &Connection,
    query: PlayerStatsQuery,
) -> Result<PlayerInsights, DomainError> {
    require_player(db, query.player)?;
    let matches = match_rows(db, &query)?;
    let mut record = MatchRecord::default();
    for row in &matches {
        record.add(row.outcome);
    }
    let thresholds = crate::configuration::sqlite::error_thresholds(db)?;
    let (groups, analysed_matches, analysis_sources) = decision_groups(db, &query, thresholds)?;

    // Per side: all decisions, checker plays, cube decisions.
    let mut totals = [[Rate::default(); 3]; 2];
    let mut own_severity = SeverityTotals::default();
    let mut categories: HashMap<(bool, InsightCategory), Rate> = HashMap::new();
    let mut category_sev: HashMap<InsightCategory, SeverityTotals> = HashMap::new();
    let mut themes: HashMap<(bool, CheckerTheme), Rate> = HashMap::new();
    let mut opponent_theme_errors = HashMap::<CheckerTheme, u64>::new();
    let mut opponent_note_errors = HashMap::<CoachNote, u64>::new();
    let mut theme_sev: HashMap<CheckerTheme, SeverityTotals> = HashMap::new();
    let mut notes: HashMap<(bool, CoachNote), Rate> = HashMap::new();
    let mut note_sev: HashMap<CoachNote, SeverityTotals> = HashMap::new();
    let mut cube = [CubeTendency::default(); 2];
    let mut score_all: HashMap<(bool, ScoreSituation), Rate> = HashMap::new();
    let mut score_own_checker: HashMap<ScoreSituation, Rate> = HashMap::new();
    let mut score_own_cube: HashMap<ScoreSituation, Rate> = HashMap::new();
    let mut score_sev: HashMap<ScoreSituation, SeverityTotals> = HashMap::new();
    let mut cube_stages = CubeStageBreakdown::default();

    // Halves (0 = earlier, 1 = recent) for trend_delta when analysed_matches >= MIN_TREND_MATCHES.
    let mut half_own_checker = [0usize; 2];
    let mut half_cat: [HashMap<InsightCategory, Rate>; 2] = Default::default();
    let mut half_theme_loss: [HashMap<CheckerTheme, f64>; 2] = Default::default();
    let mut half_note_loss: [HashMap<CoachNote, f64>; 2] = Default::default();
    let mut half_cube = [[[Rate::default(); 4]; 2]; 2]; // [side][half][cube_kind_idx]

    for group in &groups {
        let side = usize::from(!group.own);
        let half = usize::from(group.half == 2);
        let checker = group.question_kind == "checker";
        add_rate(&mut totals[side][0], group.decisions, group.loss);
        add_rate(
            &mut totals[side][if checker { 1 } else { 2 }],
            group.decisions,
            group.loss,
        );
        if group.own {
            own_severity.add_group(group);
            if checker {
                half_own_checker[half] += group.decisions;
            }
        }
        if let Some(category) = InsightCategory::of(&group.question_kind, &group.game_plan) {
            add_rate(
                categories.entry((group.own, category)).or_default(),
                group.decisions,
                group.loss,
            );
            if group.own {
                category_sev.entry(category).or_default().add_group(group);
                add_rate(
                    half_cat[half].entry(category).or_default(),
                    group.decisions,
                    group.loss,
                );
            }
        }
        if let Some(theme) = group.theme.as_deref().and_then(CheckerTheme::from_label) {
            add_rate(
                themes.entry((group.own, theme)).or_default(),
                group.errors,
                group.error_loss,
            );
            if group.own {
                theme_sev.entry(theme).or_default().add_group(group);
                *half_theme_loss[half].entry(theme).or_default() += group.error_loss;
            } else {
                *opponent_theme_errors.entry(theme).or_default() += group.errors_ge_error;
            }
        }
        for note in CoachNote::from_bits(group.theme_notes) {
            add_rate(
                notes.entry((group.own, note)).or_default(),
                group.errors,
                group.error_loss,
            );
            if group.own {
                note_sev.entry(note).or_default().add_group(group);
                *half_note_loss[half].entry(note).or_default() += group.error_loss;
            } else {
                *opponent_note_errors.entry(note).or_default() += group.errors_ge_error;
            }
        }
        if let Some(kind) = group
            .opportunity
            .as_deref()
            .and_then(MistakeKind::from_label)
            && let Some(count) = cube[side].count_mut(kind)
        {
            count.opportunities += group.decisions;
            if let Some(idx) = cube_kind_index(kind) {
                half_cube[side][half][idx].decisions += group.decisions;
            }
        }
        if group.errors > 0
            && let Some(kind) = MistakeKind::from_label(&group.mistake_kind)
            && let Some(count) = cube[side].count_mut(kind)
        {
            count.errors += group.errors;
            count.errors_ge_error += group.errors_ge_error;
            count.blunders += group.blunders;
            count.blunder_loss += group.blunder_loss;
            count.loss += group.error_loss;
            if let Some(idx) = cube_kind_index(kind) {
                half_cube[side][half][idx].loss += group.error_loss;
            }
        }
        if let Some(situation) = group
            .score_situation
            .as_deref()
            .and_then(ScoreSituation::from_label)
        {
            add_rate(
                score_all.entry((group.own, situation)).or_default(),
                group.decisions,
                group.loss,
            );
            if group.own {
                let kind_map = if checker {
                    &mut score_own_checker
                } else {
                    &mut score_own_cube
                };
                add_rate(
                    kind_map.entry(situation).or_default(),
                    group.decisions,
                    group.loss,
                );
                score_sev.entry(situation).or_default().add_group(group);
            }
        }
        if group.own {
            match group.cube_stage.as_deref() {
                Some("initial_double") => add_cube_stage(&mut cube_stages.initial_double, group),
                Some("redouble") => add_cube_stage(&mut cube_stages.redouble, group),
                Some("initial_take") => add_cube_stage(&mut cube_stages.initial_take, group),
                Some("recube_take") => add_cube_stage(&mut cube_stages.recube_take, group),
                _ => {}
            }
        }
    }

    for (side, tendency) in cube.iter_mut().enumerate() {
        for (idx, kind) in CUBE_KINDS.into_iter().enumerate() {
            if let Some(count) = tendency.count_mut(kind) {
                count.trend_delta = trend_delta(
                    analysed_matches,
                    half_cube[side][0][idx],
                    half_cube[side][1][idx],
                );
            }
        }
    }

    let [own, opponent] = totals;
    let own_total = own[0].decisions;
    let categories = InsightCategory::ALL
        .into_iter()
        .map(|category| {
            let (mine, theirs) = (
                rate(&categories, true, category),
                rate(&categories, false, category),
            );
            let sev = category_sev.get(&category).copied().unwrap_or_default();
            let earlier = half_cat[0].get(&category).copied().unwrap_or_default();
            let recent = half_cat[1].get(&category).copied().unwrap_or_default();
            CategoryInsight {
                category,
                own: mine,
                opponent: theirs,
                impact: impact(mine, theirs, mine.decisions, theirs.decisions, own_total),
                errors_ge_error: sev.errors_ge_error,
                blunders: sev.blunders,
                blunder_loss: sev.blunder_loss,
                trend_delta: trend_delta(analysed_matches, earlier, recent),
            }
        })
        .collect();
    // Themes and notes count errors among all checker plays of each side.
    let themes = CheckerTheme::ALL
        .into_iter()
        .map(|theme| {
            let (mine, theirs) = (rate(&themes, true, theme), rate(&themes, false, theme));
            let sev = theme_sev.get(&theme).copied().unwrap_or_default();
            let delta = (mine.decisions > 0)
                .then(|| {
                    trend_delta(
                        analysed_matches,
                        Rate {
                            decisions: half_own_checker[0],
                            loss: half_theme_loss[0].get(&theme).copied().unwrap_or(0.0),
                        },
                        Rate {
                            decisions: half_own_checker[1],
                            loss: half_theme_loss[1].get(&theme).copied().unwrap_or(0.0),
                        },
                    )
                })
                .flatten();
            ThemeInsight {
                opponent_errors_ge_error: *opponent_theme_errors.get(&theme).unwrap_or(&0),
                theme,
                own: mine,
                opponent: theirs,
                impact: impact(
                    mine,
                    theirs,
                    own[1].decisions,
                    opponent[1].decisions,
                    own_total,
                ),
                errors_ge_error: sev.errors_ge_error,
                blunders: sev.blunders,
                blunder_loss: sev.blunder_loss,
                trend_delta: delta,
            }
        })
        .collect();
    let notes = CoachNote::ALL
        .into_iter()
        .map(|note| {
            let (mine, theirs) = (rate(&notes, true, note), rate(&notes, false, note));
            let sev = note_sev.get(&note).copied().unwrap_or_default();
            let delta = (mine.decisions > 0)
                .then(|| {
                    trend_delta(
                        analysed_matches,
                        Rate {
                            decisions: half_own_checker[0],
                            loss: half_note_loss[0].get(&note).copied().unwrap_or(0.0),
                        },
                        Rate {
                            decisions: half_own_checker[1],
                            loss: half_note_loss[1].get(&note).copied().unwrap_or(0.0),
                        },
                    )
                })
                .flatten();
            NoteInsight {
                opponent_errors_ge_error: *opponent_note_errors.get(&note).unwrap_or(&0),
                note,
                own: mine,
                opponent: theirs,
                impact: impact(
                    mine,
                    theirs,
                    own[1].decisions,
                    opponent[1].decisions,
                    own_total,
                ),
                errors_ge_error: sev.errors_ge_error,
                blunders: sev.blunders,
                blunder_loss: sev.blunder_loss,
                trend_delta: delta,
            }
        })
        .collect();
    let score_situations = ScoreSituation::ALL
        .into_iter()
        .map(|situation| {
            let (mine, theirs) = (
                rate(&score_all, true, situation),
                rate(&score_all, false, situation),
            );
            let sev = score_sev.get(&situation).copied().unwrap_or_default();
            ScoreSituationInsight {
                situation,
                own: mine,
                opponent: theirs,
                own_checker: score_own_checker
                    .get(&situation)
                    .copied()
                    .unwrap_or_default(),
                own_cube: score_own_cube.get(&situation).copied().unwrap_or_default(),
                impact: impact(mine, theirs, mine.decisions, theirs.decisions, own_total),
                errors_ge_error: sev.errors_ge_error,
                blunders: sev.blunders,
                blunder_loss: sev.blunder_loss,
            }
        })
        .collect();
    let luck = luck_stats(db, &query)?;
    let luck_per_match = (!luck.points.is_empty())
        .then(|| luck.points.iter().map(LuckPoint::net).sum::<f64>() / luck.points.len() as f64);
    let blunder_rate = (own[0].decisions > 0)
        .then(|| 100.0 * own_severity.blunders as f64 / own[0].decisions as f64);
    let blunder_loss_share = (own[0].loss > 0.0).then(|| own_severity.blunder_loss / own[0].loss);
    Ok(PlayerInsights {
        thresholds,
        luck_matches: luck.points.len(),
        luck_pending: luck.pending,
        unrated: crate::databases::scoped_unrated(db, &query)?,
        record,
        matches: matches.len(),
        analysed_matches,
        analysis_sources,
        own: own[0],
        opponent: opponent[0],
        own_checker: own[1],
        opponent_checker: opponent[1],
        own_cube: own[2],
        opponent_cube: opponent[2],
        errors_ge_error: own_severity.errors_ge_error,
        blunders: own_severity.blunders,
        blunder_loss: own_severity.blunder_loss,
        blunder_rate,
        blunder_loss_share,
        luck_per_match,
        categories,
        themes,
        notes,
        cube: cube[0],
        opponent_cube_tendency: cube[1],
        score_situations,
        cube_stages,
    })
}

/// The player's errors of an insight as `DecisionHit` JSON, largest first.
pub(super) fn decisions(
    db: &Connection,
    query: PlayerStatsQuery,
    focus: InsightFocus,
    limit: usize,
) -> Result<Vec<serde_json::Value>, DomainError> {
    require_player(db, query.player)?;
    let scope = ScopeParams::from_query(&query);
    let base = scope.values();
    let (filter, value) = focus_filter(focus);
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let values: [&dyn ToSql; 7] = [
        base[0],
        base[1],
        base[2],
        base[3],
        base[4],
        &limit,
        value.as_ref(),
    ];
    let hits = db
        .prepare(&decisions_sql(&query, filter))?
        .query_map(params_from_iter(values), |row| {
            Ok(row.get::<_, Json<serde_json::Value>>(0)?.0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(hits)
}

/// The condition of an insight on `decision_index d`, binding `?7`.
fn focus_filter(focus: InsightFocus) -> (&'static str, Box<dyn ToSql>) {
    static SCORE: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(|| format!("({}) = ?7", decision_index::SCORE_SITUATION_EXPR));
    static STAGE: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(|| format!("({}) = ?7", decision_index::CUBE_STAGE_EXPR));
    match focus {
        InsightFocus::Score(score) => (SCORE.as_str(), Box::new(score.label())),
        InsightFocus::Stage(stage) => (STAGE.as_str(), Box::new(stage.label())),
        InsightFocus::All => ("?7 IS NOT NULL", Box::new(true)),
        InsightFocus::Category(InsightCategory::Doubling) => {
            ("d.question_kind = ?7", Box::new("cube_offer"))
        }
        InsightFocus::Category(InsightCategory::Taking) => {
            ("d.question_kind = ?7", Box::new("cube_response"))
        }
        InsightFocus::Category(category) => (
            "d.question_kind = 'checker' AND d.game_plan = ?7",
            Box::new(
                category
                    .game_plan()
                    .map(crate::position_game_plans::label)
                    .unwrap_or_default(),
            ),
        ),
        InsightFocus::Theme(theme) => ("d.theme = ?7", Box::new(theme.label())),
        InsightFocus::Note(note) => ("(d.theme_notes & ?7) <> 0", Box::new(note.bit())),
        InsightFocus::Cube(kind) => ("d.mistake_kind = ?7", Box::new(kind.label())),
    }
}

fn decisions_sql(query: &PlayerStatsQuery, filter: &str) -> String {
    format!(
        "WITH {} SELECT d.hit FROM scoped s JOIN decision_index d ON d.match_id = s.id
         WHERE {VERSUS} AND +d.player_name = s.own_name AND d.equity_loss > 0 AND {filter}
         ORDER BY d.equity_loss DESC, s.played DESC, s.id, d.seq LIMIT ?6",
        scope_sql(query)
    )
}

fn pending_luck_sql(query: &PlayerStatsQuery) -> String {
    format!(
        "WITH {} SELECT s.id FROM scoped s
         WHERE s.sides = 1
           AND EXISTS (SELECT 1 FROM positions p WHERE p.match_uuid = s.id)
           AND NOT EXISTS (SELECT 1 FROM match_luck l WHERE l.match_id = s.id
               AND l.source_revision = s.source_revision AND l.method = ?6)
         ORDER BY s.played DESC, s.created_at DESC, s.id LIMIT ?7",
        scope_sql(query)
    )
}

/// Matches of the scope whose luck is still to be calculated, latest first.
pub(super) fn pending_luck(
    db: &Connection,
    query: &PlayerStatsQuery,
    limit: usize,
) -> ApiResult<Vec<Uuid>> {
    let scope = ScopeParams::from_query(query);
    let base = scope.values();
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let method: &dyn ToSql = &luck::METHOD;
    let values: [&dyn ToSql; 7] = [base[0], base[1], base[2], base[3], base[4], method, &limit];
    Ok(db
        .prepare(&pending_luck_sql(query))?
        .query_map(params_from_iter(values), |row| Ok(row.get::<_, Id>(0)?.0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(crate) fn require(db: &Connection, player: InsightPlayer) -> Result<(), DomainError> {
    require_player(db, player)
}

#[cfg(test)]
#[path = "measurements.rs"]
mod measurements;
