//! Produce a bounded stream of replayed WC2014 matches for the storage load screen.
use anyhow::{Result, ensure};
use serde_json::json;
use std::io::{BufWriter, Write};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(args.len() == 2, "expected FIRST_ID COUNT");
    let first: i32 = args[0].parse()?;
    let count: i32 = args[1].parse()?;
    let template = include_str!("../tests/fixtures/WC2014.gnubg.sgf");
    let mut out = BufWriter::new(std::io::stdout().lock());
    for id in first
        ..first
            .checked_add(count)
            .ok_or_else(|| anyhow::anyhow!("id overflow"))?
    {
        let sgf = template.replacen(
            "EV[World Championship 2014]",
            &format!("EV[Storage trial {id}]"),
            1,
        );
        let parsed = neondojo::import::parse_sgf(&sgf)?;
        ensure!(
            parsed.games.len() == 10 && parsed.positions.len() == 460,
            "fixture changed"
        );
        let positions: Vec<_> = parsed
            .positions
            .iter()
            .enumerate()
            .map(|(i, p)| {
                json!([
                    i,
                    p.game_no,
                    p.ply,
                    p.position_id,
                    p.match_id,
                    p.notation,
                    p.dice,
                    p.board
                ])
            })
            .collect();
        serde_json::to_writer(&mut out, &json!([id, sgf, positions]))?;
        out.write_all(b"\n")?;
    }
    out.flush()?;
    Ok(())
}
