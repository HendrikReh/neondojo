//! A read-only reference from a completed XG2 v30 match. Use XG's
//! search-time forced flag, which is absent from the SGF projections.
use super::{
    analysis::cube_levels,
    container::{RECORD_BYTES, bool_at, f32_at, f64_at, i32_at, main_records},
    convert::convert_records,
};
use crate::{
    library::derived::replay_fingerprint,
    match_analysis::xg::{Action, RatedDecision, counts_offer},
};
use anyhow::{Context, Result, ensure};

#[derive(Default, Debug, Clone, PartialEq)]
pub(crate) struct Side {
    pub checker: i64,
    pub cube_depths: [i64; 2],
    pub checker_loss: f64,
    pub cube_loss: f64,
    pub decisions: Vec<RatedDecision>,
}

// Local analyses number every action in a game across both players.
#[derive(Default)]
struct Cursor {
    game: i32,
    number: i32,
}

impl Cursor {
    fn record(&mut self, player: &mut Side, action: Action, loss: Option<f64>) {
        self.number += 1;
        player.decisions.push(RatedDecision {
            game: self.game,
            number: self.number,
            action,
            loss,
        });
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct XgMatchRating {
    pub players: [String; 2],
    pub length: i32,
    pub fingerprint: Vec<u8>,
    pub sides: [Side; 2],
}

fn side(active: i32) -> Result<usize> {
    ensure!(matches!(active, -1 | 1), "Invalid XG player");
    Ok(usize::from(active == -1))
}

fn checker(row: &[u8], sides: &mut [Side; 2], cursor: &mut Cursor) -> Result<()> {
    // The request and analysis levels are zero based. An opening book
    // candidate can carry a separate level even at a 3-ply setting.
    ensure!(
        i32_at(row, 160)? == 2 && i32_at(row, 2472)? == 2 && i32_at(row, 120)? > 0,
        "Expected an analyzed 3-ply checker play"
    );
    let loss = -f64_at(row, 2312)?;
    ensure!((0.0..1000.0).contains(&loss), "Missing XG checker loss");
    let player = &mut sides[side(i32_at(row, 64)?)?];
    let counted = !bool_at(row, 2304)?;
    player.checker += i64::from(counted);
    player.checker_loss += loss;
    cursor.record(player, Action::Checker, counted.then_some(loss));
    Ok(())
}

fn cube(row: &[u8], sides: &mut [Side; 2], cursor: &mut Cursor) -> Result<()> {
    let action = i32_at(row, 16)?;
    // No cube available, or no action before the game ended.
    if matches!(action, -2 | -1) {
        ensure!(
            f64_at(row, 200)? == -1000.0,
            "Unexpected XG cube placeholder"
        );
        return Ok(());
    }
    let levels = cube_levels(row)?;
    ensure!(
        matches!(action, 0 | 1)
            && levels.requested == 2
            && matches!(levels.recorded, 1 | 2)
            && matches!(levels.performed, 1 | 2),
        "Incomplete XG cube analysis or different depth"
    );
    let depth = (levels.performed - 1) as usize;
    let actor = side(i32_at(row, 12)?)?;
    let loss = f64_at(row, 200)?;
    ensure!((0.0..1000.0).contains(&loss), "Missing XG offer loss");
    sides[actor].cube_loss += loss;
    let counted = counts_offer(
        f32_at(row, 152)?,
        f32_at(row, 156)?,
        f32_at(row, 160)?,
        action == 1,
    );
    sides[actor].cube_depths[depth] += i64::from(counted);
    cursor.record(
        &mut sides[actor],
        if action == 1 {
            Action::Double
        } else {
            Action::NoDouble
        },
        counted.then_some(loss),
    );
    if action == 1 {
        let response = -f64_at(row, 216)?;
        ensure!(
            (0.0..1000.0).contains(&response),
            "Missing XG response loss"
        );
        sides[1 - actor].cube_depths[depth] += 1;
        sides[1 - actor].cube_loss += response;
        let reply = if i32_at(row, 20)? == 1 {
            Action::Take
        } else {
            Action::Drop
        };
        cursor.record(&mut sides[1 - actor], reply, Some(response));
    }
    Ok(())
}

pub(crate) fn read_rating(path: &std::path::Path) -> Result<XgMatchRating> {
    use std::io::Read;
    let mut input = Vec::new();
    std::fs::File::open(path)?
        .take(super::container::MAX_FILE as u64 + 1)
        .read_to_end(&mut input)?;
    decode_rating(&input)
}

pub(super) fn decode_rating(input: &[u8]) -> Result<XgMatchRating> {
    let bytes = main_records(input)?;
    let records = bytes.as_chunks::<RECORD_BYTES>().0;
    let first = records.first().context("Missing XG header")?;
    ensure!(
        i32_at(first, 552)? == 30 && records.last().is_some_and(|r| r[8] == 5),
        "Expected a complete XG2 v30 match"
    );
    let (converted, game) = convert_records(&bytes)?;
    ensure!(converted.warnings.is_empty(), "Ambiguous XG replay");
    let [.., last_game, _] = records else {
        anyhow::bail!("Missing XG game footer")
    };
    ensure!(
        game.match_length > 0
            && last_game[8] == 4
            && i32_at(last_game, 12)?.max(i32_at(last_game, 16)?) >= game.match_length,
        "Expected a completed point match"
    );
    let mut sides = Default::default();
    let mut cursor = Cursor::default();
    for (index, row) in records.iter().enumerate() {
        if row[8] == 3 {
            let previous = &records[index - 1];
            ensure!(
                previous[8] == 2 && i32_at(previous, 16)? != -1,
                "Missing XG cube record"
            );
        }
        match row[8] {
            1 => {
                cursor.game += 1;
                cursor.number = 0;
            }
            2 => cube(row, &mut sides, &mut cursor)?,
            3 => checker(row, &mut sides, &mut cursor)?,
            _ => {}
        }
    }
    Ok(XgMatchRating {
        players: game.players,
        length: game.match_length,
        fingerprint: replay_fingerprint(&game.positions).context("Empty XG replay")?,
        sides,
    })
}
