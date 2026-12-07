use super::*;
use crate::{
    backgammon::{
        self,
        ids::{Field, MatchId},
    },
    engines::{EngineId, context::Context as EngineContext},
    import::{BeaverRule, MatchFormat},
};
use anyhow::{Context, Result, ensure};
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::{Postgres, Transaction};
use std::collections::BTreeMap;

#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::FromRow))]
pub(super) struct Source {
    pub occurrence_id: Uuid,
    pub match_uuid: Uuid,
    pub source_revision: i64,
    pub(super) format: MatchFormat,
    pub(super) game_no: i32,
    pub(super) kind: String,
    pub(super) notation: String,
    pub(super) player: i32,
    pub(super) board: Vec<i32>,
    pub(super) dice: Vec<i32>,
    pub(super) gnubg_match_id: String,
    pub(super) cube_enabled: Option<bool>,
    pub(super) beaver_enabled: Option<bool>,
    pub(super) max_cube_value: Option<i32>,
}

/// The largest original file read for its rollout rules.
pub(super) const MAX_RULES_SOURCE: i64 = 32 * 1024 * 1024;

/// The beaver rule and cube limit a match records; `None` where only its
/// original file can tell.
pub(super) type RecordedRules = (Option<bool>, Option<i32>);

#[cfg(any(test, feature = "postgres-reference"))]
pub(super) async fn resolve(
    tx: &mut Transaction<'_, Postgres>,
    query: RolloutTargetQuery,
) -> Result<Source, DomainError> {
    let (id, sql) = match (query.position_id, query.move_id) {
        (Some(id), None) => (
            id,
            "SELECT p.id AS occurrence_id,p.match_uuid,m.source_revision,m.format,p.game_no,'checker' AS kind,p.notation,p.player,p.board,p.dice,p.gnubg_match_id,g.cube_enabled,m.beaver_enabled,m.max_cube_value FROM positions p JOIN matches m ON m.id=p.match_uuid LEFT JOIN match_games g ON g.match_uuid=m.id AND g.game_no=p.game_no WHERE p.id=$1 FOR SHARE OF m",
        ),
        (None, Some(id)) => (
            id,
            "SELECT coalesce(e.position_uuid,e.id) AS occurrence_id,e.match_uuid,m.source_revision,m.format,e.game_no,e.kind,e.notation,e.player,e.board,e.dice,e.gnubg_match_id,g.cube_enabled,m.beaver_enabled,m.max_cube_value FROM match_moves e JOIN matches m ON m.id=e.match_uuid LEFT JOIN match_games g ON g.match_uuid=m.id AND g.game_no=e.game_no WHERE e.id=$1 FOR SHARE OF m",
        ),
        _ => {
            return Err(DomainError::invalid(
                "Identify exactly one source position or move",
            ));
        }
    };
    let source: Source = sqlx::query_as(sql)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(anyhow::Error::from)?
        .ok_or_else(DomainError::missing)?;
    crate::play::require_review_available_on(&mut **tx, source.match_uuid).await?;
    Ok(source)
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(super) async fn occurrence_exists(
    tx: &mut Transaction<'_, Postgres>,
    query: RolloutTargetQuery,
    match_uuid: Uuid,
) -> Result<bool, DomainError> {
    let (id, sql) = match (query.position_id, query.move_id) {
        (Some(id), None) => (
            id,
            "SELECT EXISTS(SELECT 1 FROM positions WHERE id=$1 AND match_uuid=$2)",
        ),
        (None, Some(id)) => (
            id,
            "SELECT EXISTS(SELECT 1 FROM match_moves WHERE id=$1 AND match_uuid=$2)",
        ),
        _ => return Ok(false),
    };
    let exists: bool = sqlx::query_scalar(sql)
        .bind(id)
        .bind(match_uuid)
        .fetch_one(&mut **tx)
        .await
        .map_err(anyhow::Error::from)?;
    Ok(exists)
}

impl Source {
    #[cfg(any(test, feature = "postgres-reference"))]
    pub(super) async fn rules(
        &self,
        tx: &mut Transaction<'_, Postgres>,
    ) -> Result<(bool, i32), DomainError> {
        let recorded = self.recorded_rules()?;
        if let (Some(beaver), Some(max_cube)) = recorded {
            return Ok((beaver, max_cube));
        }
        let bytes: Option<Vec<u8>> = sqlx::query_scalar(
            "SELECT original FROM matches WHERE id=$1 AND octet_length(original)>0 AND octet_length(original)<=$2",
        )
        .bind(self.match_uuid)
        .bind(MAX_RULES_SOURCE)
        .fetch_optional(&mut **tx)
        .await
        .map_err(anyhow::Error::from)?;
        self.rules_from_original(recorded, bytes).await
    }

    /// The rules the match records, without its original file.
    pub(super) fn recorded_rules(&self) -> Result<RecordedRules, DomainError> {
        let money = EngineContext::decode(&self.gnubg_match_id)
            .map_err(invalid)?
            .away1
            == 0;
        let beaver_rule = self.format.beaver_rule();
        if money && matches!(beaver_rule, BeaverRule::Unknown) {
            return Err(DomainError::invalid(
                "The money transcript does not record its beaver rule",
            ));
        }
        let persisted_beaver = if !money {
            Some(false)
        } else {
            self.beaver_enabled.or(match beaver_rule {
                BeaverRule::Off => Some(false),
                BeaverRule::InOriginal | BeaverRule::Unknown => None,
            })
        };
        let persisted_max_cube = self
            .max_cube_value
            .or((self.format == MatchFormat::Mat).then_some(32768));
        Ok((persisted_beaver, persisted_max_cube))
    }

    /// The rules of [`recorded_rules`](Self::recorded_rules) completed from
    /// the match's original file, at most [`MAX_RULES_SOURCE`] bytes.
    pub(super) async fn rules_from_original(
        &self,
        (persisted_beaver, persisted_max_cube): RecordedRules,
        bytes: Option<Vec<u8>>,
    ) -> Result<(bool, i32), DomainError> {
        let money = EngineContext::decode(&self.gnubg_match_id)
            .map_err(invalid)?
            .away1
            == 0;
        if let (Some(beaver), Some(max_cube)) = (persisted_beaver, persisted_max_cube) {
            return Ok((beaver, max_cube));
        }
        if let Some(bytes) = bytes.filter(|bytes| !bytes.is_empty()) {
            let format = self.format;
            let (beaver, cap) =
                tokio::task::spawn_blocking(move || format.extract_rollout_rules(&bytes))
                    .await
                    .map_err(anyhow::Error::from)?
                    .map_err(invalid)?;
            return Ok((
                persisted_beaver
                    .or(beaver)
                    .context("Original beaver rule is unavailable")
                    .map_err(invalid)?,
                persisted_max_cube
                    .or(cap)
                    .context("Original cube limit is unavailable")
                    .map_err(invalid)?,
            ));
        }
        // Previously retained SGF and BGF sources could only have the default cap.
        if !money || matches!(self.format, MatchFormat::Sgf | MatchFormat::Bgf) {
            return Ok((false, persisted_max_cube.unwrap_or(32768)));
        }
        Err(DomainError::invalid(
            "Original source rules are unavailable",
        ))
    }

    pub(super) fn choices(&self) -> Result<Vec<RolloutChoice>> {
        if self.kind != "checker" {
            return Ok(vec![]);
        }
        let board = backgammon::board::validate_slice(&self.board)?;
        let dice: [i32; 2] = self
            .dice
            .as_slice()
            .try_into()
            .context("Missing source dice")?;
        let played =
            crate::move_assessments::after_checker_play(*board, self.player, dice, &self.notation);
        let mut choices = BTreeMap::new();
        for path in backgammon::checker_paths(board, self.player, dice)? {
            choices.entry(path.board).or_insert_with(|| {
                let is_played = Some(path.board) == played;
                let notation = if is_played {
                    self.notation.clone()
                } else {
                    let mut local = backgammon::local_board(board, self.player);
                    path.steps
                        .iter()
                        .map(|&(from, to, _)| {
                            let hit = to > 0 && to < 25 && local[to] == -1;
                            local[from] -= 1;
                            if to > 0 {
                                if local[to] == -1 {
                                    local[to] = 0;
                                    local[0] -= 1;
                                }
                                local[to] += 1;
                            }
                            backgammon::notation::format_step(from, to, hit)
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                RolloutChoice {
                    notation,
                    board: path.board.to_vec(),
                    played: is_played,
                }
            });
        }
        Ok(choices.into_values().collect())
    }

    pub(super) fn prepare(
        self,
        request: CreateRolloutRequest,
        beaver: bool,
        max_cube_value: i32,
    ) -> Result<LocalRolloutResult> {
        let settings = request.subject.settings();
        let decision_plies = request.decision_plies.unwrap_or(settings.decision_plies);
        ensure!(
            (1..=settings.decision_plies).contains(&decision_plies),
            "Rollout decision depth must be between 1 and {} ply",
            settings.decision_plies
        );
        let engine = request.engine()?;
        let tachiai = engine == EngineId::TachiAi;
        let puretd = engine == EngineId::PureTd;
        let shared_dice = tachiai || puretd;
        ensure!(
            request.cubeful.is_none() || (tachiai && request.subject == RolloutSubject::Checker),
            "Only TachiAI's checker rollouts choose between cubeful and cubeless trials"
        );
        let mut mid = MatchId::decode(&self.gnubg_match_id).context("Invalid source Match ID")?;
        let context = EngineContext::decode(&self.gnubg_match_id)?;
        let source_cube = self
            .cube_enabled
            .context("Source cube rules have not been cataloged")?;
        ensure!(
            (1..=32768).contains(&max_cube_value)
                && (max_cube_value > 1 || !source_cube)
                && (max_cube_value as u32).is_power_of_two()
                && context.cube_value <= max_cube_value,
            "Unsupported cube limit"
        );
        // BGBlitz rolls checker plays out without the cube unless asked to,
        // at any score: only its cubeless trials have variance reduction.
        let cube_enabled = source_cube
            && (!tachiai
                || request.subject == RolloutSubject::Cube
                || request.cubeful == Some(true));
        ensure!(
            tachiai || cube_enabled || (context.away1 == 0 && !context.jacoby),
            "A cubeless checker rollout requires money play without Jacoby"
        );
        let mut choices = Vec::new();
        let mut responder = false;
        match request.subject {
            RolloutSubject::Checker => {
                ensure!(
                    self.kind == "checker"
                        && context.player == self.player
                        && !context.pending_double,
                    "Choose a checker decision"
                );
                ensure!(
                    self.dice == context.dice || self.dice == [context.dice[1], context.dice[0]],
                    "Checker dice do not match the source Match ID"
                );
                ensure!(
                    request.boards.len() == 2 && request.boards[0] != request.boards[1],
                    "Select two distinct legal final boards"
                );
                choices = self
                    .choices()?
                    .into_iter()
                    .filter(|c| request.boards.contains(&c.board))
                    .collect();
                ensure!(
                    choices.len() == 2,
                    "Both selected boards must be legal outcomes of this roll"
                );
            }
            RolloutSubject::Cube => {
                ensure!(
                    request.boards.is_empty() && matches!(self.kind.as_str(), "cube" | "checker"),
                    "Choose a cube decision without checker candidates"
                );
                responder = self.kind == "cube"
                    && matches!(
                        self.notation.to_ascii_lowercase().as_str(),
                        "take" | "drop" | "pass"
                    );
                ensure!(
                    context.pending_double == responder
                        && self.player
                            == if responder {
                                1 - context.player
                            } else {
                                context.player
                            },
                    "Inconsistent original cube action"
                );
                ensure!(
                    source_cube
                        && context.cube_value < max_cube_value
                        && mid.can_double(context.player)
                        && (self.kind == "cube" || self.board != backgammon::initial_board()),
                    "Doubling is unavailable at this decision"
                );
                mid.set(Field::DIE_0, 0);
                mid.set(Field::DIE_1, 0);
                mid.set(Field::DOUBLED, 0);
                mid.set(Field::TURN, context.player);
            }
        }
        // Canonical board ordering is supplied by choices(). SHA-256 domain separation
        // selects distinct deterministic native dice streams for the two independent calls.
        let mut stream_seeds = Vec::new();
        for index in 0..choices.len().max(1) {
            // TachiAI (BGBlitz) and PureTD roll out every play on the same dice;
            // a BGBlitz trial whose seed (this one plus three per trial) is 0 would read the clock.
            let stream = if shared_dice { 0 } else { index };
            let mut hash = Sha256::new();
            hash.update(b"NeonDojo rollout dice v1");
            hash.update(request.seed.to_be_bytes());
            hash.update([stream as u8]);
            let bytes = hash.finalize();
            let seed = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) & 0x3fff_ffff;
            stream_seeds.push(if shared_dice {
                seed.max(1)
            } else {
                seed | ((index as u32) << 30)
            });
        }
        Ok(LocalRolloutResult {
            subject: request.subject,
            occurrence_id: self.occurrence_id,
            match_uuid: self.match_uuid,
            source_revision: self.source_revision,
            game_no: self.game_no,
            source_action: self.notation,
            gnubg_match_id: self.gnubg_match_id,
            evaluation_match_id: mid.encode(),
            before_board: self.board,
            choices,
            player: self.player,
            responder,
            trials: request.trials,
            truncation_plies: request.truncation_plies,
            seed: request.seed,
            stream_seeds,
            checker_plies: decision_plies,
            cube_plies: decision_plies,
            // TachiAI and PureTD always read their bearoff databases and know no beaver.
            // TachiAI reduces variance only without the cube; PureTD always reduces variance.
            bearoff_db: shared_dice || settings.bearoff_db,
            cube_enabled,
            beaver: !shared_dice && beaver && cube_enabled && context.away1 == 0,
            max_cube_value,
            variance_reduction: puretd || (tachiai && !cube_enabled),
            equity_unit: if cube_enabled {
                "cubeful_equity"
            } else {
                "cubeless_equity"
            }
            .into(),
            lines: vec![],
            pre_roll_probabilities: None,
            gap: None,
            gap_interval: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backgammon::ids;

    fn source(player: i32) -> Source {
        Source {
            occurrence_id: Uuid::nil(),
            match_uuid: Uuid::nil(),
            source_revision: 3,
            format: MatchFormat::Sgf,
            game_no: 1,
            kind: "checker".into(),
            notation: "8/5 6/5".into(),
            player,
            board: backgammon::initial_board().to_vec(),
            dice: vec![3, 1],
            gnubg_match_id: ids::match_id(7, [2, 4], 1, 3, false, false, player, [3, 1]),
            cube_enabled: Some(true),
            beaver_enabled: None,
            max_cube_value: None,
        }
    }

    fn request(subject: RolloutSubject) -> CreateRolloutRequest {
        CreateRolloutRequest {
            position_id: Some(Uuid::nil()),
            move_id: None,
            subject,
            boards: vec![],
            decision_plies: None,
            trials: 36,
            truncation_plies: Some(2),
            seed: 42,
            engine: None,
            cubeful: None,
        }
    }

    #[test]
    fn both_colours_keep_canonical_unique_boards_and_streams_with_reversed_input() {
        for player in [0, 1] {
            let options = source(player).choices().unwrap();
            assert!(options.len() > 2);
            let mut req = request(RolloutSubject::Checker);
            req.boards = vec![options[1].board.clone(), options[0].board.clone()];
            let first = source(player).prepare(req.clone(), false, 32768).unwrap();
            req.boards.reverse();
            let other = source(player).prepare(req, false, 32768).unwrap();
            assert_eq!(
                serde_json::to_value(first.choices).unwrap(),
                serde_json::to_value(other.choices).unwrap()
            );
            assert_eq!(first.stream_seeds, other.stream_seeds);
            assert_ne!(first.stream_seeds[0], first.stream_seeds[1]);
        }
    }

    #[test]
    fn rollout_depth_is_validated_and_saved_for_both_policies() {
        let mut req = request(RolloutSubject::Checker);
        req.boards = source(0)
            .choices()
            .unwrap()
            .into_iter()
            .take(2)
            .map(|c| c.board)
            .collect();
        for (requested, expected) in [(None, 2), (Some(1), 1), (Some(2), 2)] {
            req.decision_plies = requested;
            let saved = source(0).prepare(req.clone(), false, 8).unwrap();
            assert_eq!(
                (saved.checker_plies, saved.cube_plies),
                (expected, expected)
            );
            assert!(saved.bearoff_db);
        }
        for invalid in [0, 3] {
            req.decision_plies = Some(invalid);
            assert!(source(0).prepare(req.clone(), false, 8).is_err());
        }
        let mut cube = request(RolloutSubject::Cube);
        cube.decision_plies = Some(2);
        assert!(redouble(false, 1, true).prepare(cube, false, 8).is_err());
    }

    #[test]
    fn forced_play_and_blocked_bar_cannot_form_a_comparison() {
        for blocked in [true, false] {
            let mut src = source(0);
            src.board = vec![0; 26];
            if blocked {
                src.board[25] = 1;
                src.board[19..=24].fill(-2);
            } else {
                src.board[1] = 1;
                src.board[24] = -1;
            }
            assert!(src.choices().unwrap().len() <= 1);
            assert!(
                src.prepare(request(RolloutSubject::Checker), false, 32768)
                    .is_err()
            );
        }
    }

    fn redouble(crawford: bool, owner: i32, money: bool) -> Source {
        let mut src = source(1);
        src.kind = "cube".into();
        src.notation = "Double".into();
        src.dice = vec![0, 0];
        src.gnubg_match_id = ids::match_id(
            if money { 0 } else { 7 },
            if money { [0, 0] } else { [6, 3] },
            2,
            owner,
            crawford,
            false,
            1,
            [0, 0],
        );
        src
    }

    #[test]
    fn post_crawford_redouble_and_money_rules_are_explicit() {
        let cube = request(RolloutSubject::Cube);
        let accepted = redouble(false, 1, false)
            .prepare(cube.clone(), false, 8)
            .unwrap();
        let ctx = EngineContext::decode(&accepted.evaluation_match_id).unwrap();
        assert_eq!(
            (ctx.away1, ctx.away2, ctx.cube_value, ctx.cube_owner),
            (4, 1, 2, neongammon_engine::cube::CubeOwner::Player)
        );
        for (src, limit) in [
            (redouble(true, 1, false), 8),
            (redouble(false, 0, false), 8),
            (redouble(false, 1, false), 2),
        ] {
            assert!(src.prepare(cube.clone(), false, limit).is_err());
        }
        assert!(
            redouble(false, 1, true)
                .prepare(cube.clone(), false, 8)
                .is_ok()
        );
        assert!(
            redouble(false, 1, true)
                .prepare(cube.clone(), true, 8)
                .unwrap()
                .beaver
        );
        let mut disabled = redouble(false, 1, true);
        disabled.cube_enabled = Some(false);
        assert!(disabled.prepare(cube, false, 8).is_err());
    }

    #[test]
    fn beaver_gaps_use_the_responders_best_legal_choice_on_the_requested_scale() {
        let line = |equity| RolloutLine {
            label: String::new(),
            board: None,
            trials: 36,
            equity,
            standard_error: Some(0.1),
            probabilities: None,
        };
        let mut result = redouble(false, 1, true)
            .prepare(request(RolloutSubject::Cube), true, 8)
            .unwrap();
        result.lines = vec![line(-0.5), line(-0.2), line(1.), line(-0.4)];
        result.set_gap();
        assert!((result.gap.unwrap() - 0.1).abs() < 1e-12);
        result.responder = true;
        for row in &mut result.lines {
            row.equity = -row.equity;
        }
        result.set_gap();
        assert!((result.gap.unwrap() - 1.4).abs() < 1e-12);
        assert_eq!(result.gap_interval, None);
    }

    #[test]
    fn cubeless_checker_and_signed_checker_gap() {
        let mut src = source(0);
        src.cube_enabled = Some(false);
        src.gnubg_match_id = ids::match_id(0, [0, 0], 1, 3, false, false, 0, [3, 1]);
        let mut req = request(RolloutSubject::Checker);
        req.boards = src
            .choices()
            .unwrap()
            .into_iter()
            .take(2)
            .map(|c| c.board)
            .collect();
        let mut result = src.prepare(req, false, 32768).unwrap();
        assert_eq!(result.equity_unit, "cubeless_equity");
        let line = |equity| RolloutLine {
            label: String::new(),
            board: None,
            trials: 36,
            equity,
            standard_error: Some(0.01),
            probabilities: None,
        };
        for (gap, spans) in [(0.001, true), (0.1, false)] {
            result.lines = vec![line(gap), line(0.)];
            result.set_gap();
            let [low, high] = result.gap_interval.unwrap();
            assert_eq!(low <= 0. && high >= 0., spans);
        }
    }

    #[test]
    fn tachiai_rolls_out_as_bgblitz_does() {
        let boards = |src: &Source| -> Vec<Vec<i32>> {
            src.choices()
                .unwrap()
                .into_iter()
                .take(2)
                .map(|c| c.board)
                .collect()
        };
        let mut req = request(RolloutSubject::Checker);
        req.engine = Some("tachiai".into());
        req.boards = boards(&source(0));
        // Both plays on the same dice, never on a zero seed. Without a
        // word about the cube: cubeless at the match score, with variance
        // reduction.
        for seed in [0, 1, 42, u32::MAX] {
            req.seed = seed;
            let saved = source(0).prepare(req.clone(), true, 8).unwrap();
            assert_eq!(saved.stream_seeds.len(), 2);
            assert_eq!(saved.stream_seeds[0], saved.stream_seeds[1]);
            assert!((1..=0x3fff_ffff).contains(&saved.stream_seeds[0]));
            assert!(saved.bearoff_db && !saved.beaver);
            assert!(!saved.cube_enabled && saved.variance_reduction);
            assert_eq!(saved.equity_unit, "cubeless_equity");
        }
        // With the cube BGBlitz has no variance reduction.
        req.cubeful = Some(true);
        let cubeful = source(0).prepare(req.clone(), true, 8).unwrap();
        assert!(cubeful.cube_enabled && !cubeful.variance_reduction && !cubeful.beaver);
        assert_eq!(cubeful.equity_unit, "cubeful_equity");
        // A game without the cube has none to play with.
        let mut cubeless = source(0);
        cubeless.cube_enabled = Some(false);
        cubeless.gnubg_match_id = ids::match_id(0, [0, 0], 1, 3, false, false, 0, [3, 1]);
        let mut money = req.clone();
        money.boards = boards(&cubeless);
        let saved = cubeless.prepare(money, true, 8).unwrap();
        assert!(!saved.cube_enabled && saved.variance_reduction);
        req.cubeful = None;
        // Another seed gives other dice; NeonGammon's streams stay as they were.
        let first = source(0).prepare(req.clone(), false, 8).unwrap();
        req.seed = 7;
        let other = source(0).prepare(req.clone(), false, 8).unwrap();
        assert_ne!(first.stream_seeds, other.stream_seeds);
        req.engine = Some("neongammon".into());
        let sage = source(0).prepare(req.clone(), false, 8).unwrap();
        req.engine = None;
        let default = source(0).prepare(req.clone(), false, 8).unwrap();
        assert_eq!(sage.stream_seeds, default.stream_seeds);
        assert_ne!(sage.stream_seeds[0], sage.stream_seeds[1]);
        assert!(default.cube_enabled);
        assert!(
            !serde_json::to_value(&default)
                .unwrap()
                .as_object()
                .unwrap()
                .contains_key("variance_reduction")
        );
        // The cube choice is TachiAI's, for checker plays.
        req.cubeful = Some(false);
        assert!(source(0).prepare(req.clone(), false, 8).is_err());
        req.cubeful = None;
        for unknown in ["gnubg", "xg"] {
            req.engine = Some(unknown.into());
            assert!(source(0).prepare(req.clone(), false, 8).is_err());
        }
        // A cube decision is rolled out with the cube; BGBlitz knows no beaver.
        let mut cube = request(RolloutSubject::Cube);
        cube.engine = Some("tachiai".into());
        let saved = redouble(false, 1, true)
            .prepare(cube.clone(), true, 8)
            .unwrap();
        assert!(saved.cube_enabled && !saved.beaver && !saved.variance_reduction);
        assert_eq!(saved.stream_seeds.len(), 1);
        cube.cubeful = Some(true);
        assert!(redouble(false, 1, true).prepare(cube, true, 8).is_err());
    }

    #[test]
    fn puretd_rolls_out_cubeful_and_cubeless_with_shared_dice_and_vr() {
        let boards = |src: &Source| -> Vec<Vec<i32>> {
            src.choices()
                .unwrap()
                .into_iter()
                .take(2)
                .map(|c| c.board)
                .collect()
        };
        let mut req = request(RolloutSubject::Checker);
        req.engine = Some("puretd".into());
        req.boards = boards(&source(0));
        // Cubeful by default when cube is enabled, on shared dice, with variance reduction.
        let saved = source(0).prepare(req.clone(), true, 8).unwrap();
        assert_eq!(saved.stream_seeds.len(), 2);
        assert_eq!(saved.stream_seeds[0], saved.stream_seeds[1]);
        assert!((1..=0x3fff_ffff).contains(&saved.stream_seeds[0]));
        assert!(saved.bearoff_db && !saved.beaver);
        assert!(saved.cube_enabled && saved.variance_reduction);
        assert_eq!(saved.equity_unit, "cubeful_equity");
        // Cubeless money without Jacoby also gets shared dice and variance reduction.
        let mut cubeless = source(0);
        cubeless.cube_enabled = Some(false);
        cubeless.gnubg_match_id = ids::match_id(0, [0, 0], 1, 3, false, false, 0, [3, 1]);
        let mut money = req.clone();
        money.boards = boards(&cubeless);
        let saved_cl = cubeless.prepare(money, true, 8).unwrap();
        assert!(!saved_cl.cube_enabled && saved_cl.variance_reduction && !saved_cl.beaver);
        assert_eq!(saved_cl.equity_unit, "cubeless_equity");
        // `cubeful` flag stays exclusive to TachiAI.
        req.cubeful = Some(false);
        assert!(source(0).prepare(req, false, 8).is_err());
        // Cube decision: cubeful with variance reduction, no beaver.
        let mut cube = request(RolloutSubject::Cube);
        cube.engine = Some("puretd".into());
        let saved_cube = redouble(false, 1, true).prepare(cube, true, 8).unwrap();
        assert!(saved_cube.cube_enabled && !saved_cube.beaver && saved_cube.variance_reduction);
        assert_eq!(saved_cube.stream_seeds.len(), 1);
    }

    #[test]
    fn hitting_alternative_choice_preserves_star_hit_marker() {
        let mut src = source(0);
        let mut board = [0; 26];
        // White has two checkers on 8 and 6; Black has a blot on 5 and checkers on 24.
        board[8] = 2;
        board[6] = 13;
        board[5] = -1;
        board[24] = -14;
        src.board = board.to_vec();
        src.dice = vec![3, 1];
        // Played move avoids hitting on 5 (6/3 6/5 is hitting, 6/3 8/7 is non-hitting).
        src.notation = "8/7 6/3".into();
        let choices = src.choices().unwrap();
        let hitting = choices
            .iter()
            .find(|choice| !choice.played && choice.board[0] == -1)
            .expect("expected a hitting alternative choice");
        assert!(
            hitting.notation.contains('*'),
            "hitting alternative should retain '*' marker: {}",
            hitting.notation
        );
    }

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn retained_xg_point_and_money_saved_positions_preserve_rollout_rules(
        pool: sqlx::PgPool,
    ) {
        // 1. Real XG point match: import, save position, delete source match, resolve rules.
        let point_bytes = include_bytes!("../../tests/fixtures/WC2014.xg");
        let point_sgf = crate::import::xg_to_sgf(point_bytes).unwrap();
        let point_parsed = crate::import::parse_sgf(&point_sgf).unwrap();
        let point_expected = crate::import::xg_rollout_rules(point_bytes).unwrap();
        let point_match = crate::store::import_match(
            &pool,
            "WC2014.xg",
            "xg",
            point_bytes,
            &point_sgf,
            &point_parsed,
        )
        .await
        .unwrap()
        .r#match
        .id;
        let point_pos: Uuid = sqlx::query_scalar(
            "SELECT id FROM positions WHERE match_uuid=$1 ORDER BY ordinal LIMIT 1",
        )
        .bind(point_match)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO saved_positions(position_uuid) VALUES($1)")
            .bind(point_pos)
            .execute(&pool)
            .await
            .unwrap();
        {
            let mut tx = pool.begin().await.unwrap();
            crate::position_retention::preserve(&mut tx, point_match)
                .await
                .unwrap();
            sqlx::query("DELETE FROM matches WHERE id=$1")
                .bind(point_match)
                .execute(&mut *tx)
                .await
                .unwrap();
            tx.commit().await.unwrap();
        }
        {
            let mut tx = pool.begin().await.unwrap();
            let src = resolve(
                &mut tx,
                RolloutTargetQuery {
                    position_id: Some(point_pos),
                    move_id: None,
                    subject: None,
                },
            )
            .await
            .unwrap();
            let rules = src.rules(&mut tx).await.unwrap();
            assert_eq!(rules, (false, point_expected.1));
        }

        // 2. Real XG money match (also simulate pre-0104 NULL columns before preserve).
        let money_bytes = include_bytes!("../../tests/fixtures/xg-rollout.xg");
        let money_sgf = crate::import::xg_to_sgf(money_bytes).unwrap();
        let money_parsed = crate::import::parse_sgf(&money_sgf).unwrap();
        let money_expected = crate::import::xg_rollout_rules(money_bytes).unwrap();
        let money_match = crate::store::import_match(
            &pool,
            "xg-rollout.xg",
            "xg",
            money_bytes,
            &money_sgf,
            &money_parsed,
        )
        .await
        .unwrap()
        .r#match
        .id;
        // Clear persisted columns to verify preserve() derives them from original before dropping it.
        sqlx::query("UPDATE matches SET beaver_enabled=NULL, max_cube_value=NULL WHERE id=$1")
            .bind(money_match)
            .execute(&pool)
            .await
            .unwrap();
        let money_pos: Uuid = sqlx::query_scalar(
            "SELECT id FROM positions WHERE match_uuid=$1 ORDER BY ordinal LIMIT 1",
        )
        .bind(money_match)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO saved_positions(position_uuid) VALUES($1)")
            .bind(money_pos)
            .execute(&pool)
            .await
            .unwrap();
        {
            let mut tx = pool.begin().await.unwrap();
            crate::position_retention::preserve(&mut tx, money_match)
                .await
                .unwrap();
            sqlx::query("DELETE FROM matches WHERE id=$1")
                .bind(money_match)
                .execute(&mut *tx)
                .await
                .unwrap();
            tx.commit().await.unwrap();
        }
        {
            let mut tx = pool.begin().await.unwrap();
            let src = resolve(
                &mut tx,
                RolloutTargetQuery {
                    position_id: Some(money_pos),
                    move_id: None,
                    subject: None,
                },
            )
            .await
            .unwrap();
            let rules = src.rules(&mut tx).await.unwrap();
            assert_eq!(rules, money_expected);
        }
    }
}
