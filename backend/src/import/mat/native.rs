//! Convert one Jellyfish game to SGF. Keep move coordinates relative to the
//! mover until the rules module expands any joined checker runs.

use super::{Cell, Column};
use crate::{
    backgammon::{expand_joined_play, notation::parse_steps},
    import::{
        match_context::MatchContext,
        sgf::{GameContext, GameReplay, coord::encode_point, escape_value},
    },
};
use anyhow::{Context, Result, ensure};
use std::fmt::Write;

#[derive(Debug)]
pub(super) struct Unreadable;

impl std::fmt::Display for Unreadable {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Unrecognised move in MAT transcript")
    }
}

fn checker(board: &[i32; 26], side: i32, text: &str) -> Result<String> {
    let (roll, notation) = text.split_once(':').context(Unreadable)?;
    let roll = roll.trim();
    let &[d1 @ b'1'..=b'6', d2 @ b'1'..=b'6'] = roll.as_bytes() else {
        return Err(anyhow::Error::msg(Unreadable));
    };
    let dice = [i32::from(d1 - b'0'), i32::from(d2 - b'0')];
    let notation = notation.trim();
    ensure!(notation.len() <= 160, "MAT: checker notation too long");
    let runs = if notation.is_empty() {
        Vec::new()
    } else {
        let normalized = notation.replace("25/", "bar/").replace("/0", "/off");
        parse_steps(&normalized).context(Unreadable)?
    };
    let mut value = roll.to_owned();
    let mut copy = *board;
    for (from, to) in expand_joined_play(&mut copy, side, dice, &runs)? {
        value.push(encode_point(from, side)?);
        value.push(encode_point(to, side)?);
    }
    Ok(value)
}

pub(super) struct Game {
    index: usize,
    replay: GameReplay,
    body: String,
    award: Option<String>,
    resignation: Option<Cell>,
}

impl Game {
    pub(super) fn new(
        index: usize,
        length: i32,
        scores: [i32; 2],
        crawford: bool,
        jacoby: bool,
    ) -> Self {
        let context = GameContext {
            length,
            scores,
            crawford,
            jacoby,
            cube_enabled: true,
            decision_ids: Vec::new(),
        };
        Self {
            index,
            replay: GameReplay::new(context, 32768),
            body: String::new(),
            award: None,
            resignation: None,
        }
    }

    pub(super) fn unresolved_resignation(&mut self) -> Option<Cell> {
        self.resignation.take()
    }

    pub(super) fn accept(&mut self, cell: &Cell) -> Result<()> {
        let side = match cell.column {
            Column::Left => 0,
            Column::Right => 1,
        };
        let color = if side == 0 { 'W' } else { 'B' };
        ensure!(cell.text.len() <= 180, "MAT: move cell too long");
        let lower = cell.text.to_ascii_lowercase();
        ensure!(self.award.is_none(), "MAT: move after result");
        let mut words = lower.split_whitespace();
        let first = words.next().context(Unreadable)?;
        if first == "wins" {
            let points = words
                .next()
                .and_then(|s| s.parse::<i32>().ok())
                .context(Unreadable)?;
            ensure!((1..=32767).contains(&points), "MAT: invalid award");
            ensure!(
                matches!(words.next(), Some("point" | "points"))
                    && matches!(
                        words.collect::<Vec<_>>().as_slice(),
                        [] | ["and", "the", "match"]
                    ),
                "MAT: invalid result"
            );
            ensure!(
                self.resignation
                    .as_ref()
                    .is_none_or(|marker| marker.column != cell.column),
                "MAT: resignation awarded to resigning player"
            );
            let reason = if self.replay.finished() { "" } else { "R" };
            self.award = Some(format!("{color}+{points}{reason}"));
            self.resignation = None;
            return Ok(());
        }
        ensure!(
            self.resignation.is_none() && !self.replay.finished(),
            "MAT: move after end of game"
        );
        let value = match lower.as_str() {
            "resigns" | "wants to resign" => {
                self.resignation = Some(cell.clone());
                return Ok(());
            }
            "takes" | "take" => "take".into(),
            "drops" | "drop" | "passes" => "drop".into(),
            _ if first == "doubles" || first == "double" => {
                let target = words.next();
                if let Some(marker) = target {
                    let value = if marker == "=>" {
                        words.next().context(Unreadable)?
                    } else {
                        marker
                    };
                    ensure!(
                        value.parse::<i32>()? == 2 * self.replay.cube() && words.next().is_none(),
                        "MAT: invalid double value"
                    );
                }
                "double".into()
            }
            _ => checker(self.replay.board(), side, &cell.text)?,
        };
        self.replay
            .apply_action(self.index, side, &value, &mut Vec::new(), None)?;
        write!(self.body, ";{color}[{value}]")?;
        Ok(())
    }

    pub(super) fn write(
        self,
        out: &mut String,
        players: [&str; 2],
        metadata: &MatchContext,
        use_crawford: bool,
        truncated: bool,
    ) -> Result<()> {
        let context = self.replay.context();
        let [ws, bs] = context.scores;
        let [white, black] = players.map(escape_value);
        write!(
            out,
            "(;FF[4]GM[6]CA[UTF-8]MI[length:{}][game:{}][ws:{ws}][bs:{bs}]PW[{white}]PB[{black}]",
            context.length, self.index
        )?;
        if self.index == 0 {
            metadata.write_sgf(out);
        }
        if context.crawford {
            out.push_str("RU[Crawford:CrawfordGame]");
        } else if use_crawford {
            out.push_str("RU[Crawford]");
        } else if context.jacoby {
            out.push_str("RU[Jacoby]");
        }
        if let Some(award) = self.award {
            write!(out, "RE[{award}]")?;
        } else if truncated && !self.replay.finished() {
            // Prevent the SGF reader from inferring an award from the next
            // game's scores when the deciding moves were discarded.
            out.push_str("RE[?]");
        }
        writeln!(out, "{})", self.body)?;
        Ok(())
    }
}

/// The match date a MAT transcript declares in a `; [EventDate "YYYY.MM.DD"]`
/// header comment. A transcript without a valid declaration has no date.
pub(crate) fn event_date(source: &[u8]) -> Option<chrono::NaiveDate> {
    String::from_utf8_lossy(source).lines().find_map(|line| {
        let comment = line
            .trim_start_matches('\u{feff}')
            .strip_prefix([';', '#'])?;
        let value = comment.trim_start().strip_prefix("[EventDate \"")?;
        let mut parts = value.split('"').next()?.trim().split('.');
        let year = parts.next()?.parse::<i32>().ok().filter(|year| *year > 0)?;
        let month = parts.next()?.parse::<u32>().ok()?;
        let day = parts.next()?.parse::<u32>().ok()?;
        if parts.next().is_some() {
            return None;
        }
        chrono::NaiveDate::from_ymd_opt(year, month, day)
    })
}

#[cfg(test)]
use crate::{
    backgammon::initial_board,
    import::sgf::{coord::decode_point, one, parse_sgf, parse_trees, serialize_trees, setup},
};

#[cfg(test)]
/// GNUbg's MAT reader can retain a joined overshoot bearoff in its SGF output
/// (for example 6/off with 52), despite expanding other joined checker runs.
/// Expand only the native MAT boundary; public SGF remains explicit and strict.
///
/// Without an `EventDate` header GNUbg writes the modification time of its
/// temporary input file as `DT`. Its `DT` is therefore replaced by the date
/// the transcript declares, and a missing date stays missing.
pub(crate) fn normalize_native_sgf(
    input: &str,
    declared_date: Option<chrono::NaiveDate>,
) -> Result<String> {
    let mut trees = parse_trees(input)?;
    for root in trees.iter_mut().filter_map(|nodes| nodes.first_mut()) {
        root.remove("DT");
    }
    if let (Some(date), Some(root)) = (
        declared_date,
        trees.first_mut().and_then(|nodes| nodes.first_mut()),
    ) {
        root.insert("DT".to_owned(), vec![date.format("%Y-%m-%d").to_string()]);
    }
    for (game, nodes) in trees.iter_mut().enumerate() {
        let mut board = initial_board();
        let mut ply = 0;
        for node in nodes {
            setup(node, &mut board)?;
            for (property, player) in [("W", 0), ("B", 1)] {
                let Some(value) = one(node, property)? else {
                    continue;
                };
                if matches!(value, "double" | "take" | "drop") {
                    continue;
                }
                let bytes = value.as_bytes();
                ensure!(
                    (2..=10).contains(&bytes.len())
                        && bytes.len().is_multiple_of(2)
                        && bytes[..2].iter().all(|d| (b'1'..=b'6').contains(d)),
                    "MAT: malformed native checker move {value}"
                );
                let dice = [i32::from(bytes[0] - b'0'), i32::from(bytes[1] - b'0')];
                let runs = bytes[2..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| {
                        Ok((
                            decode_point(pair[0], player)?,
                            decode_point(pair[1], player)?,
                        ))
                    })
                    .collect::<Result<Vec<_>>>()?;
                let steps = expand_joined_play(&mut board, player, dice, &runs)
                    .with_context(|| format!("MAT game {}, checker ply {}", game + 1, ply + 1))?;
                let mut expanded = value[..2].to_owned();
                for (from, to) in steps {
                    expanded.push(encode_point(from, player)?);
                    expanded.push(encode_point(to, player)?);
                }
                node.insert(property.to_owned(), vec![expanded]);
                ply += 1;
            }
        }
    }
    let output = serialize_trees(&trees);
    // Check turns, cube state and match context as well as checker legality
    // before any native artifact is returned for persistence.
    parse_sgf(&output)?;
    Ok(output)
}
