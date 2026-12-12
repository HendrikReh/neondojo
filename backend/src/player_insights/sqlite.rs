//! Player statistics and insights on the SQLite library.
//!
//! Every query starts from the CTE `scoped`: one row per match of the
//! player's scope in the time window, with the player's side, the names of
//! both sides as the decision index stores them, and the recorded winner.
//! Decisions are read from the decision index of those matches by name, so
//! the player's own decisions and the opponent's are told apart per match.
use super::{
    CategoryInsight, CubeTendency, DicePhase, DicePhaseStats, DiceStats, InsightCategory,
    InsightFocus, InsightPlayer, LengthStats, LuckPoint, LuckStats, MAX_RIVALS, MatchOutcome,
    MatchRecord, NoteInsight, PlayerInsights, PlayerStats, PlayerStatsQuery, RECENT_RESULTS, Rate,
    RivalStats, RollCounts, ThemeInsight, impact, luck,
};
use crate::{
    api::{ApiError, ApiResult},
    backgammon::board::has_contact,
    checker_themes::{CheckerTheme, CoachNote},
    domain_error::DomainError,
    player_directory::sqlite::DISPLAY_NAME,
    recurring_mistakes::MistakeKind,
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
/// profile id) and `?2` (the first played date or NULL).
fn scope_sql(query: &PlayerStatsQuery) -> String {
    let virtual_profile = matches!(query.player, InsightPlayer::Virtual(_));
    let sides = crate::player_scope::sqlite::sides(virtual_profile, query.independent_only);
    format!(
        "player_sides AS ({sides}),
         scoped_sides AS (
             SELECT match_id AS id, min(side) AS side, count(DISTINCT side) AS sides
             FROM player_sides GROUP BY match_id
         ),
         scoped AS MATERIALIZED (
             SELECT m.id, x.side, x.sides, m.match_length, m.source_revision, m.created_at,
                 {PLAYED} AS played,
                 CASE WHEN m.result_state = 'completed' AND m.white_score IS NOT NULL
                          AND m.black_score IS NOT NULL AND m.white_score <> m.black_score
                      THEN m.white_score < m.black_score END AS winner,
                 nd_lower(trim(CASE x.side WHEN 0 THEN m.white ELSE m.black END)) AS own_name,
                 nd_lower(trim(CASE x.side WHEN 0 THEN m.black ELSE m.white END))
                     AS opponent_name,
                 CASE x.side WHEN 0 THEN m.black ELSE m.white END AS opponent_text
             FROM scoped_sides x JOIN matches m ON m.id = x.id
             WHERE NOT m.collection_only AND (?2 IS NULL OR {PLAYED} >= ?2)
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
const VERSUS: &str = "s.sides = 1 AND s.own_name <> s.opponent_name";

fn base_params(query: &PlayerStatsQuery) -> (Id, Option<String>) {
    let id = match query.player {
        InsightPlayer::Profile(id) | InsightPlayer::Virtual(id) => id,
    };
    (Id(id), query.since.map(|date| date.to_string()))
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

/// The lowercase match names of the player's scope.
fn names(db: &Connection, player: InsightPlayer) -> rusqlite::Result<Vec<String>> {
    let (sql, id) = match player {
        InsightPlayer::Profile(id) => (
            "SELECT DISTINCT nd_lower(trim(a.name)) FROM player_aliases a
             WHERE a.profile_id = ?1 ORDER BY 1",
            id,
        ),
        InsightPlayer::Virtual(id) => (
            "SELECT DISTINCT nd_lower(trim(a.name)) FROM virtual_player_members v
             JOIN player_aliases a ON a.profile_id = v.profile_id
             WHERE v.virtual_id = ?1 ORDER BY 1",
            id,
        ),
    };
    db.prepare(sql)?
        .query_map([Id(id)], |row| row.get(0))?
        .collect()
}

/// Bring the decision index of the player's matches up to date.
pub(crate) async fn refresh(library: &Store, query: PlayerStatsQuery) -> Result<(), DomainError> {
    let names = library
        .read(move |db| -> Result<Vec<String>, DomainError> {
            require_player(db, query.player)?;
            Ok(names(db, query.player)?)
        })
        .await?;
    if names.is_empty() {
        return Ok(());
    }
    crate::recurring_mistakes::sqlite::refresh_scope(library, None, names, query.independent_only)
        .await?;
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
}

fn match_rows_sql(query: &PlayerStatsQuery) -> String {
    format!(
        "WITH {} SELECT s.id, s.sides, s.match_length,
             CASE WHEN s.sides <> 1 OR s.winner IS NULL THEN NULL ELSE s.winner = s.side END,
             a.profile_id,
             coalesce((SELECT {DISPLAY_NAME} FROM player_profiles p WHERE p.id = a.profile_id),
                 trim(s.opponent_text))
         FROM scoped s
         LEFT JOIN match_players mp ON mp.match_id = s.id AND mp.side = 1 - s.side
         LEFT JOIN player_aliases a ON a.id = mp.alias_id
         ORDER BY s.played DESC, s.created_at DESC, s.id",
        scope_sql(query)
    )
}

/// The scope's matches, latest first.
fn match_rows(db: &Connection, query: &PlayerStatsQuery) -> rusqlite::Result<Vec<MatchRow>> {
    let (id, since) = base_params(query);
    db.prepare(&match_rows_sql(query))?
        .query_map(rusqlite::params![id, since], |row| {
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
         WHERE {VERSUS} AND d.player_name IN (s.own_name, s.opponent_name)
         GROUP BY 1, 2, 3",
        scope_sql(query)
    )
}

/// Checker and cube totals per match of the scope, for both sides.
fn match_rates(
    db: &Connection,
    query: &PlayerStatsQuery,
) -> rusqlite::Result<HashMap<Uuid, MatchRates>> {
    let (id, since) = base_params(query);
    let mut rates: HashMap<Uuid, MatchRates> = HashMap::new();
    let mut statement = db.prepare(&match_rates_sql(query))?;
    let mut rows = statement.query(rusqlite::params![id, since])?;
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

fn rivals(matches: &[MatchRow], rates: &HashMap<Uuid, MatchRates>) -> Vec<RivalStats> {
    struct Acc {
        profile_id: Option<Uuid>,
        name: String,
        record: MatchRecord,
        own: Rate,
        opponent: Rate,
        recent: Vec<MatchOutcome>,
    }
    let mut rivals: HashMap<String, Acc> = HashMap::new();
    // Latest matches come first, so the first results seen are the recent ones.
    for row in matches.iter().filter(|row| row.sides == 1) {
        let key = match row.opponent_profile {
            Some(id) => format!("id:{id}"),
            None => format!("name:{}", row.opponent_name.trim().to_lowercase()),
        };
        let acc = rivals.entry(key).or_insert_with(|| Acc {
            profile_id: row.opponent_profile,
            name: row.opponent_name.clone(),
            record: MatchRecord::default(),
            own: Rate::default(),
            opponent: Rate::default(),
            recent: Vec::new(),
        });
        acc.record.add(row.outcome);
        if acc.recent.len() < RECENT_RESULTS {
            acc.recent.push(row.outcome);
        }
        if let Some(match_rates) = rates.get(&row.id) {
            let (own, opponent) = (sum(&match_rates.own), sum(&match_rates.opponent));
            acc.own.decisions += own.decisions;
            acc.own.loss += own.loss;
            acc.opponent.decisions += opponent.decisions;
            acc.opponent.loss += opponent.loss;
        }
    }
    let mut rivals: Vec<RivalStats> = rivals
        .into_values()
        .map(|acc| RivalStats {
            profile_id: acc.profile_id,
            name: acc.name,
            record: acc.record,
            rate: acc.own.value(),
            opponent_rate: acc.opponent.value(),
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
    rivals.truncate(MAX_RIVALS);
    rivals
}

fn dice_sql(query: &PlayerStatsQuery) -> String {
    format!(
        "WITH {} SELECT s.side, p.player, p.die1, p.die2, p.board,
             p.ordinal = (SELECT min(f.ordinal) FROM positions f
                 WHERE f.match_uuid = p.match_uuid AND f.game_no = p.game_no)
         FROM scoped s JOIN positions p ON p.match_uuid = s.id
         WHERE s.sides = 1",
        scope_sql(query)
    )
}

/// Roll counts per phase from the recorded plays of the scope's matches
/// against an opponent.
fn dice(db: &Connection, query: &PlayerStatsQuery) -> rusqlite::Result<DiceStats> {
    let (id, since) = base_params(query);
    let mut phases =
        [DicePhase::Opening, DicePhase::Contact, DicePhase::Race].map(|phase| DicePhaseStats {
            phase,
            own: RollCounts::default(),
            opponent: RollCounts::default(),
        });
    let (mut won, mut lost) = (0, 0);
    let mut statement = db.prepare(&dice_sql(query))?;
    let mut rows = statement.query(rusqlite::params![id, since])?;
    while let Some(row) = rows.next()? {
        let side: i32 = row.get(0)?;
        let player: i32 = row.get(1)?;
        let (die1, die2): (i32, i32) = (row.get(2)?, row.get(3)?);
        let board = row.get::<_, Board>(4)?.points();
        let first: bool = row.get(5)?;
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
             l.skipped_rolls, json_array_length(l.games),
             EXISTS (SELECT 1 FROM positions p WHERE p.match_uuid = s.id)
         FROM scoped s
         LEFT JOIN match_luck l ON l.match_id = s.id AND l.source_revision = s.source_revision
             AND l.method = ?3
         WHERE s.sides = 1
         ORDER BY s.played, s.created_at, s.id",
        scope_sql(query)
    )
}

/// The scope's matches against an opponent with their calculated luck.
pub(super) fn luck_stats(db: &Connection, query: &PlayerStatsQuery) -> rusqlite::Result<LuckStats> {
    let (id, since) = base_params(query);
    let mut statement = db.prepare(&luck_sql(query))?;
    let mut rows = statement.query(rusqlite::params![id, since, luck::METHOD])?;
    let mut stats = LuckStats {
        matches: 0,
        pending: 0,
        points: Vec::new(),
        method: luck::METHOD,
    };
    while let Some(row) = rows.next()? {
        stats.matches += 1;
        let luck: Option<(f64, f64)> = row
            .get::<_, Option<f64>>(4)?
            .zip(row.get::<_, Option<f64>>(5)?);
        let Some((white, black)) = luck else {
            if row.get::<_, bool>(8)? {
                stats.pending += 1;
            }
            continue;
        };
        let side: i32 = row.get(1)?;
        let (own, opponent) = if side == 0 {
            (white, black)
        } else {
            (black, white)
        };
        stats.points.push(LuckPoint {
            match_id: row.get::<_, Id>(0)?.0,
            played: row.get(2)?,
            match_length: row.get(3)?,
            games: usize::try_from(row.get::<_, i64>(7)?).unwrap_or(0),
            own,
            opponent,
            skipped_rolls: usize::try_from(row.get::<_, i64>(6)?).unwrap_or(0),
        });
    }
    Ok(stats)
}

pub(super) fn stats(db: &Connection, query: PlayerStatsQuery) -> Result<PlayerStats, DomainError> {
    require_player(db, query.player)?;
    let matches = match_rows(db, &query)?;
    let rates = match_rates(db, &query)?;
    let mut record = MatchRecord::default();
    for row in &matches {
        record.add(row.outcome);
    }
    Ok(PlayerStats {
        record,
        lengths: lengths(&matches, &rates),
        rivals: rivals(&matches, &rates),
        dice: dice(db, &query)?,
        luck: luck_stats(db, &query)?,
    })
}

/// Decision totals of the scope grouped by side and every stored label.
struct DecisionGroup {
    own: bool,
    question_kind: String,
    game_plan: String,
    opportunity: Option<String>,
    mistake_kind: String,
    theme: Option<String>,
    theme_notes: i64,
    errors: usize,
    error_loss: f64,
    decisions: usize,
    loss: f64,
}

fn decision_groups_sql(query: &PlayerStatsQuery) -> String {
    format!(
        "WITH {} SELECT d.player_name = s.own_name, d.question_kind, d.game_plan,
             d.opportunity, d.mistake_kind, d.theme, d.theme_notes,
             count(*) FILTER (WHERE d.equity_loss > 0),
             coalesce(sum(d.equity_loss) FILTER (WHERE d.equity_loss > 0), 0),
             count(*), sum(d.equity_loss)
         FROM scoped s JOIN decision_index d ON d.match_id = s.id
         WHERE {VERSUS} AND d.player_name IN (s.own_name, s.opponent_name)
         GROUP BY 1, 2, 3, 4, 5, 6, 7",
        scope_sql(query)
    )
}

fn analysed_sql(query: &PlayerStatsQuery) -> String {
    format!(
        "WITH {} SELECT count(*) FROM scoped s
         WHERE {VERSUS} AND EXISTS (SELECT 1 FROM decision_index d
             WHERE d.match_id = s.id AND +d.player_name = s.own_name)",
        scope_sql(query)
    )
}

fn decision_groups(
    db: &Connection,
    query: &PlayerStatsQuery,
) -> rusqlite::Result<(Vec<DecisionGroup>, usize)> {
    let (id, since) = base_params(query);
    let groups = db
        .prepare(&decision_groups_sql(query))?
        .query_map(rusqlite::params![id, since], |row| {
            Ok(DecisionGroup {
                own: row.get(0)?,
                question_kind: row.get(1)?,
                game_plan: row.get(2)?,
                opportunity: row.get(3)?,
                mistake_kind: row.get(4)?,
                theme: row.get(5)?,
                theme_notes: row.get(6)?,
                errors: usize::try_from(row.get::<_, i64>(7)?).unwrap_or(0),
                error_loss: row.get(8)?,
                decisions: usize::try_from(row.get::<_, i64>(9)?).unwrap_or(0),
                loss: row.get(10)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let analysed: i64 =
        db.query_row(&analysed_sql(query), rusqlite::params![id, since], |row| {
            row.get(0)
        })?;
    Ok((groups, usize::try_from(analysed).unwrap_or(0)))
}

fn rate<K: std::hash::Hash + Eq>(map: &HashMap<(bool, K), Rate>, own: bool, key: K) -> Rate {
    map.get(&(own, key)).copied().unwrap_or_default()
}

fn add_rate(rate: &mut Rate, decisions: usize, loss: f64) {
    rate.decisions += decisions;
    rate.loss += loss;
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
    let (groups, analysed_matches) = decision_groups(db, &query)?;

    // Per side: all decisions, checker plays, cube decisions.
    let mut totals = [[Rate::default(); 3]; 2];
    let mut categories: HashMap<(bool, InsightCategory), Rate> = HashMap::new();
    let mut themes: HashMap<(bool, CheckerTheme), Rate> = HashMap::new();
    let mut notes: HashMap<(bool, CoachNote), Rate> = HashMap::new();
    let mut cube = [CubeTendency::default(); 2];
    for group in &groups {
        let side = usize::from(!group.own);
        let checker = group.question_kind == "checker";
        add_rate(&mut totals[side][0], group.decisions, group.loss);
        add_rate(
            &mut totals[side][if checker { 1 } else { 2 }],
            group.decisions,
            group.loss,
        );
        if let Some(category) = InsightCategory::of(&group.question_kind, &group.game_plan) {
            add_rate(
                categories.entry((group.own, category)).or_default(),
                group.decisions,
                group.loss,
            );
        }
        if let Some(theme) = group.theme.as_deref().and_then(CheckerTheme::from_label) {
            add_rate(
                themes.entry((group.own, theme)).or_default(),
                group.errors,
                group.error_loss,
            );
        }
        for note in CoachNote::from_bits(group.theme_notes) {
            add_rate(
                notes.entry((group.own, note)).or_default(),
                group.errors,
                group.error_loss,
            );
        }
        if let Some(count) = group
            .opportunity
            .as_deref()
            .and_then(MistakeKind::from_label)
            .and_then(|kind| cube[side].count_mut(kind))
        {
            count.opportunities += group.decisions;
        }
        if group.errors > 0
            && let Some(count) = MistakeKind::from_label(&group.mistake_kind)
                .and_then(|kind| cube[side].count_mut(kind))
        {
            count.errors += group.errors;
            count.loss += group.error_loss;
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
            CategoryInsight {
                category,
                own: mine,
                opponent: theirs,
                impact: impact(mine, theirs, mine.decisions, theirs.decisions, own_total),
            }
        })
        .collect();
    // Themes and notes count errors among all checker plays of each side.
    let themes = CheckerTheme::ALL
        .into_iter()
        .map(|theme| {
            let (mine, theirs) = (rate(&themes, true, theme), rate(&themes, false, theme));
            ThemeInsight {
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
            }
        })
        .collect();
    let notes = CoachNote::ALL
        .into_iter()
        .map(|note| {
            let (mine, theirs) = (rate(&notes, true, note), rate(&notes, false, note));
            NoteInsight {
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
            }
        })
        .collect();
    let luck = luck_stats(db, &query)?;
    let luck_per_match = (!luck.points.is_empty())
        .then(|| luck.points.iter().map(LuckPoint::net).sum::<f64>() / luck.points.len() as f64);
    Ok(PlayerInsights {
        record,
        matches: matches.len(),
        analysed_matches,
        own: own[0],
        opponent: opponent[0],
        own_checker: own[1],
        opponent_checker: opponent[1],
        own_cube: own[2],
        opponent_cube: opponent[2],
        luck_per_match,
        categories,
        themes,
        notes,
        cube: cube[0],
        opponent_cube_tendency: cube[1],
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
    let (id, since) = base_params(&query);
    let (filter, value) = focus_filter(focus);
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let values: [&dyn ToSql; 4] = [&id, &since, &limit, value.as_ref()];
    let hits = db
        .prepare(&decisions_sql(&query, filter))?
        .query_map(params_from_iter(values), |row| {
            Ok(row.get::<_, Json<serde_json::Value>>(0)?.0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(hits)
}

/// The condition of an insight on `decision_index d`, binding `?4`.
fn focus_filter(focus: InsightFocus) -> (&'static str, Box<dyn ToSql>) {
    match focus {
        InsightFocus::All => ("?4 IS NOT NULL", Box::new(true)),
        InsightFocus::Category(InsightCategory::Doubling) => {
            ("d.question_kind = ?4", Box::new("cube_offer"))
        }
        InsightFocus::Category(InsightCategory::Taking) => {
            ("d.question_kind = ?4", Box::new("cube_response"))
        }
        InsightFocus::Category(category) => (
            "d.question_kind = 'checker' AND d.game_plan = ?4",
            Box::new(
                category
                    .game_plan()
                    .map(crate::position_game_plans::label)
                    .unwrap_or_default(),
            ),
        ),
        InsightFocus::Theme(theme) => ("d.theme = ?4", Box::new(theme.label())),
        InsightFocus::Note(note) => ("(d.theme_notes & ?4) <> 0", Box::new(note.bit())),
        InsightFocus::Cube(kind) => ("d.mistake_kind = ?4", Box::new(kind.label())),
    }
}

fn decisions_sql(query: &PlayerStatsQuery, filter: &str) -> String {
    format!(
        "WITH {} SELECT d.hit FROM scoped s JOIN decision_index d ON d.match_id = s.id
         WHERE {VERSUS} AND +d.player_name = s.own_name AND d.equity_loss > 0 AND {filter}
         ORDER BY d.equity_loss DESC, s.played DESC, s.id, d.seq LIMIT ?3",
        scope_sql(query)
    )
}

fn pending_luck_sql(query: &PlayerStatsQuery) -> String {
    format!(
        "WITH {} SELECT s.id FROM scoped s
         WHERE s.sides = 1
           AND EXISTS (SELECT 1 FROM positions p WHERE p.match_uuid = s.id)
           AND NOT EXISTS (SELECT 1 FROM match_luck l WHERE l.match_id = s.id
               AND l.source_revision = s.source_revision AND l.method = ?3)
         ORDER BY s.played DESC, s.created_at DESC, s.id LIMIT ?4",
        scope_sql(query)
    )
}

/// Matches of the scope whose luck is still to be calculated, latest first.
pub(super) fn pending_luck(
    db: &Connection,
    query: &PlayerStatsQuery,
    limit: usize,
) -> ApiResult<Vec<Uuid>> {
    let (id, since) = base_params(query);
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    Ok(db
        .prepare(&pending_luck_sql(query))?
        .query_map(rusqlite::params![id, since, luck::METHOD, limit], |row| {
            Ok(row.get::<_, Id>(0)?.0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(super) fn require(db: &Connection, player: InsightPlayer) -> Result<(), DomainError> {
    require_player(db, player)
}

#[cfg(test)]
#[path = "measurements.rs"]
mod measurements;
