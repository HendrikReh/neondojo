//! In-process play and recording. No engine is consulted to accept a move.
//! A roll in progress lives in the saved ID. Only committed decisions go in SGF.
use super::{
    CheckerTurn, NativeRequest, NativeSnapshot, OpeningRoll, PlayHistory, PlayMove, PlayPhase,
    PlaySession,
};
use crate::backgammon::{
    checker_paths,
    game::Game,
    local_board,
    notation::{format_step, parse_steps},
};
use crate::import::sgf::coord::encode_point;
use anyhow::{Context, Result, bail, ensure};
use std::collections::HashSet;

pub(super) struct Table {
    game: Game,
    game_no: i32,
    history: Vec<PlayHistory>,
    sgf: String,
    opening: Option<OpeningRoll>,
    pub(super) rolls: Vec<[u8; 2]>,
}

fn roll() -> [i32; 2] {
    std::array::from_fn(|_| rand::random_range(1..=6))
}

fn moves(game: &Game) -> Result<Vec<PlayMove>> {
    let mut seen = HashSet::new();
    let mut moves = Vec::new();
    let player = game.player();
    let before = local_board(&game.board, player);
    for path in checker_paths(&game.board, player, game.dice)? {
        // Several orders can reach one board. The board UI still gets every path.
        if !seen.insert(path.board) {
            continue;
        }
        let mut hits = HashSet::new();
        let notation = path
            .steps
            .iter()
            .map(|&(from, to, _)| {
                let hit = to != 0 && before[to] == -1 && hits.insert(to);
                format_step(from, to, hit)
            })
            .collect::<Vec<_>>()
            .join(" ");
        moves.push(PlayMove {
            notation,
            steps: CheckerTurn::from_path(&path, player).steps,
        });
    }
    Ok(moves)
}

impl Table {
    pub(super) fn live(
        session: &PlaySession,
        previous: Option<(&str, &str)>,
        request: &NativeRequest<'_>,
    ) -> Result<Self> {
        let (sgf, id) = previous.unwrap_or_default();
        let mut table = if request.action == "opening_roll" {
            let mut rolls = Vec::new();
            if let Some(pair) = request.manual_dice {
                rolls.push(pair);
            } else {
                loop {
                    let pair = roll();
                    rolls.push(pair);
                    if pair[0] != pair[1] {
                        break;
                    }
                }
            }
            Self::open(
                request.match_length,
                session.scores,
                session.game_no,
                sgf,
                false,
                rolls,
            )?
        } else {
            ensure!(
                id == format!(
                    "{}:{}",
                    session.position.position_id, session.position.gnubg_match_id
                ),
                "Inconsistent play checkpoint"
            );
            let mut restored = Self::restore(id, session.game_no, sgf)?;
            // Match IDs store 15 bits per score. Money sessions can exceed that.
            if session.match_length == 0 {
                restored.game.scores = session.scores;
                ensure!(restored.game.id() == id, "Inconsistent money score");
            }
            ensure!(
                restored.game.scores == session.scores
                    && restored.game.length == session.match_length
                    && restored.game.board.as_slice() == session.position.board
                    && restored.game.player() == session.position.player,
                "Inconsistent match state"
            );
            restored
        };
        table.history = session.history.clone();
        Ok(table)
    }

    pub(super) fn open(
        length: i32,
        scores: [i32; 2],
        game_no: i32,
        previous: &str,
        cubeless: bool,
        rolls: Vec<[i32; 2]>,
    ) -> Result<Self> {
        let pair = *rolls.last().context("Missing opening dice")?;
        ensure!(
            rolls[..rolls.len() - 1]
                .iter()
                .all(|d| d[0] == d[1] && (1..=6).contains(&d[0])),
            "Invalid opening ties"
        );
        let game = Game::open(
            length,
            scores,
            previous.contains("CrawfordGame"),
            cubeless,
            pair,
        )?;
        let rules = if cubeless {
            "NoCube"
        } else if game.jacoby() {
            "Jacoby"
        } else if game.crawford {
            "Crawford:CrawfordGame"
        } else {
            "Crawford"
        };
        let sgf = format!(
            "{previous}(;GM[6]FF[4]CA[UTF-8]PW[White]PB[Black]MI[length:{length}][game:{}][ws:{}][bs:{}]RU[{rules}])",
            game_no - 1,
            scores[0],
            scores[1]
        );
        let opening = OpeningRoll {
            white_die: pair[0],
            black_die: pair[1],
            winner: game.player(),
            rolls,
        };
        Ok(Self {
            game,
            game_no,
            history: vec![],
            sgf,
            opening: Some(opening),
            rolls: vec![],
        })
    }

    pub(super) fn restore(id: &str, game_no: i32, sgf: &str) -> Result<Self> {
        Ok(Self {
            game: Game::restore(id, false)?,
            game_no,
            history: vec![],
            sgf: sgf.trim_end().into(),
            opening: None,
            rolls: vec![],
        })
    }

    pub(super) fn recording(self) -> String {
        self.sgf
    }

    pub(super) async fn step(&mut self, req: &NativeRequest<'_>) -> Result<NativeSnapshot> {
        let player = self.game.player();
        let before = self.game.dice;
        let mut declined = false;
        let mut node = None;
        let mut notation = req.action;
        let mut dice = vec![];
        let award = match req.action {
            "opening_roll" | "start_opening_move" | "inspect" => None,
            "roll" => {
                self.game.roll(req.manual_dice.unwrap_or_else(roll))?;
                None
            }
            "move" | "pass" => {
                let steps = if req.action == "pass" {
                    vec![]
                } else {
                    notation = req.notation.context("Missing checker play")?;
                    parse_steps(notation).context("Invalid checker notation")?
                };
                let mut value = format!("{}{}", before[0], before[1]);
                for &(from, to) in &steps {
                    value.push(encode_point(from, player)?);
                    value.push(encode_point(to, player)?);
                }
                node = Some(value);
                dice = before.to_vec();
                self.game.play(&steps)?
            }
            "double" => {
                self.game.offer()?;
                node = Some("double".into());
                None
            }
            "take" => {
                self.game.take()?;
                node = Some("take".into());
                None
            }
            "drop" => {
                node = Some("drop".into());
                Some(self.game.drop_cube()?)
            }
            "resign" if req.human_vs_human || req.accept_resignation == Some(true) => Some(
                self.game
                    .resign(req.resign_level.context("Missing resignation level")?)?,
            ),
            "resign" => {
                declined = true;
                None
            }
            _ => bail!("Unknown play action"),
        };
        if let Some(value) = node.as_ref() {
            let color = if player == 0 { "W" } else { "B" };
            ensure!(self.sgf.pop() == Some(')'), "Invalid play recording");
            self.sgf.push_str(&format!(";{color}[{value}])"));
        }
        if node.is_some() || award.is_some() {
            self.history.push(PlayHistory {
                player,
                dice,
                notation: notation.to_owned(),
            });
        }
        let game = &self.game;
        let phase = if let Some(result) = award {
            let start = self.sgf.rfind("(;").context("Missing game root")? + 2;
            let color = if result.winner == 0 { "W" } else { "B" };
            let suffix = if req.action == "resign" { "R" } else { "" };
            self.sgf
                .insert_str(start, &format!("RE[{color}+{}{suffix}]", result.points));
            if game.length > 0 && game.scores[result.winner as usize] >= game.length {
                PlayPhase::MatchOver
            } else {
                PlayPhase::GameOver
            }
        } else if req.action == "opening_roll" {
            PlayPhase::OpeningResult
        } else if game.offered {
            PlayPhase::DoubleResponse
        } else if game.dice == [0, 0] {
            PlayPhase::Roll
        } else {
            PlayPhase::Move
        };
        ensure!(
            self.sgf.len() <= crate::import::sgf::MAX_SGF_BYTES,
            "Play recording exceeds size limit"
        );
        let legal_moves = if matches!(phase, PlayPhase::Move) {
            if req.match_bots.is_some() {
                self.rolls.push(game.dice.map(|d| d as u8));
            }
            let state = game.clone();
            tokio::task::spawn_blocking(move || moves(&state)).await??
        } else {
            Vec::new()
        };
        Ok(NativeSnapshot {
            native_id: game.id(),
            board: game.board.to_vec(),
            player: game.player(),
            dice: if game.dice == [0, 0] {
                vec![]
            } else {
                game.dice.to_vec()
            },
            phase,
            can_double: game.can_double(),
            legal_moves,
            history: self.history.clone(),
            scores: game.scores,
            game_no: self.game_no,
            winner: award.map(|a| a.winner),
            opening: self.opening.take(),
            resignation_declined: declined,
            match_rolls: self.rolls.clone(),
            bot_costs: None,
        })
    }
}
