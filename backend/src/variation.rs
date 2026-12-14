//! Temporary checker lines. Replay each ply against the stored root before
//! calling the selected engine. No synthetic match, job, PR or card is stored.
use crate::{
    api::{self, AppState, MatchAnalysisEngine},
    backgammon::{
        checker_paths,
        ids::{self, Field, MatchId},
    },
    domain_error::DomainError,
    engine::{Analysis, Distribution},
    model::Position,
};
use anyhow::{Context, Result, ensure};
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct Turn {
    pub dice: [i32; 2],
    pub after: [i32; 26],
}

#[derive(Clone, Debug)]
pub struct Line {
    pub origin: Uuid,
    pub turns: Vec<Turn>,
    pub dice: [i32; 2],
    /// Hypothetical non-Crawford score. The cube and its owner stay fixed.
    pub away: Option<[i32; 2]>,
}

pub struct Request {
    pub line: Line,
    pub engine: MatchAnalysisEngine,
    pub all_rolls: bool,
}

pub enum Evaluation {
    Checker(Analysis),
    Rolls(Distribution),
}

impl Line {
    pub fn project(&self, source: &Position) -> Result<Position> {
        ensure!(self.origin == source.id, "Variation source changed");
        let mut state =
            MatchId::decode(&source.gnubg_match_id).context("Invalid source match ID")?;
        ensure!(
            state.get(Field::DOUBLED) == 0 && state.get(Field::RESIGNED) == 0,
            "A checker decision is required"
        );
        let mut board: [i32; 26] = source.board.as_slice().try_into()?;
        let mut player = source.player;
        ensure!(
            matches!(player, 0 | 1) && state.get(Field::ON_ROLL) == player,
            "Source player mismatch"
        );
        for turn in &self.turns {
            let paths = checker_paths(&board, player, turn.dice)?;
            ensure!(
                if paths.is_empty() {
                    turn.after == board
                } else {
                    paths.iter().any(|path| path.board == turn.after)
                },
                "Illegal variation turn"
            );
            board = turn.after;
            player = 1 - player;
        }
        ensure!(
            self.dice.iter().all(|d| (1..=6).contains(d)),
            "Invalid roll"
        );
        if let Some(away) = self.away {
            ensure!(
                away.iter().all(|n| (2..=25).contains(n)),
                "Unsupported score"
            );
            let length = state.get(Field::LENGTH).max(away[0]).max(away[1]);
            state.set(Field::LENGTH, length);
            state.set(Field::SCORE_0, length - away[0]);
            state.set(Field::SCORE_1, length - away[1]);
            state.set(Field::NO_JACOBY, 1);
            state.set(Field::CRAWFORD, 0);
        }
        state.set(Field::ON_ROLL, player);
        state.set(Field::TURN, player);
        state.set(Field::DIE_0, self.dice[0].max(self.dice[1]));
        state.set(Field::DIE_1, self.dice[0].min(self.dice[1]));
        Ok(Position {
            position_id: ids::position_id(&board, player),
            gnubg_match_id: state.encode(),
            player,
            board: board.to_vec(),
            dice: self.dice.to_vec(),
            notation: String::new(),
            ..source.clone()
        })
    }
}

fn unavailable(e: anyhow::Error) -> DomainError {
    DomainError::unavailable(format!("{e:#}"))
}

pub(crate) async fn evaluate(
    state: &AppState,
    request: Request,
) -> Result<Evaluation, DomainError> {
    let source = api::get_position_by_id(state, request.line.origin).await?;
    let cube = crate::store::matches_sqlite::evaluation_cube_rule(state.library(), &source)
        .await?
        .native_cube_enabled()
        .map_err(unavailable)?;
    let position = tokio::task::spawn_blocking(move || request.line.project(&source))
        .await
        .map_err(anyhow::Error::from)?
        .map_err(|e| DomainError::invalid(format!("{e:#}")))?;
    if !position.board.iter().any(|v| *v > 0) || !position.board.iter().any(|v| *v < 0) {
        return Err(DomainError::invalid("The game has ended"));
    }
    let (settings, snapshot) =
        crate::settings::snapshot_for_analysis(state, None, Some(request.engine.id()))
            .await
            .map_err(unavailable)?;
    let plies = settings.analysis_plies;
    if !crate::configuration::engine_depths(&snapshot.engine_id, "analysis").contains(&plies) {
        return Err(DomainError::invalid(
            "Depth is not verified for the selected engine",
        ));
    }
    let engine = snapshot
        .engine()
        .and_then(|e| e.for_checker_rules(cube, &position.gnubg_match_id))
        .map_err(unavailable)?;
    if request.all_rolls {
        let rolls: Vec<_> = (1..=6).flat_map(|a| (a..=6).map(move |b| [a, b])).collect();
        let analyses = engine
            .analyze_rolls(
                &position.position_id,
                &position.gnubg_match_id,
                plies,
                &rolls,
                |_| async { Ok(()) },
            )
            .await
            .map_err(unavailable)?;
        crate::jobs::roll_distribution(&rolls, analyses, plies)
            .map(Evaluation::Rolls)
            .map_err(unavailable)
    } else {
        engine
            .analyze(&position.position_id, &position.gnubg_match_id, plies, None)
            .await
            .map(Evaluation::Checker)
            .map_err(unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replays_both_sides_and_preserves_source_and_cube() -> Result<()> {
        let board = crate::backgammon::initial_board();
        let source = Position {
            id: Uuid::new_v4(),
            match_uuid: Uuid::new_v4(),
            ordinal: 1,
            game_no: 1,
            ply: 1,
            player: 0,
            cube_enabled: Some(true),
            dice: vec![3, 1],
            board: board.to_vec(),
            notation: "8/5 6/5".into(),
            position_id: ids::position_id(&board, 0),
            gnubg_match_id: ids::match_id(7, [3, 2], 2, 1, false, false, 0, [3, 1]),
        };
        let mut line = Line {
            origin: source.id,
            turns: vec![],
            dice: [4, 4],
            away: Some([2, 4]),
        };
        let mut current = board;
        for player in [0, 1] {
            let after = checker_paths(&current, player, [3, 1])?[0].board;
            line.turns.push(Turn {
                dice: [3, 1],
                after,
            });
            let projected = line.project(&source)?;
            assert_eq!(projected.player, 1 - player);
            let id = MatchId::decode(&projected.gnubg_match_id).unwrap();
            assert_eq!((id.get(Field::SCORE_0), id.get(Field::SCORE_1)), (5, 3));
            assert_eq!(
                (id.get(Field::CUBE_OWNER), id.get(Field::CUBE_LOG2)),
                (1, 1)
            );
            assert_eq!(
                ids::decode_board(&projected.position_id, &projected.gnubg_match_id)?,
                after
            );
            current = after;
        }
        assert_eq!(source.board, board);
        line.away = Some([1, 4]);
        assert!(line.project(&source).is_err());
        line.away = None;
        line.turns[0].after = board;
        assert!(line.project(&source).is_err());
        Ok(())
    }
}
