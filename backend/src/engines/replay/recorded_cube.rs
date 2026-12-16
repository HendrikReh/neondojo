//! Offline check for native money sessions. Only aggregate counts are reported.
use super::PreparedMatch;
use crate::backgammon::{ids, initial_board};
use crate::engines::context::{Context, to_neongammon};
use crate::import::EvaluationCubeRule;
use anyhow::{Context as _, Result, ensure};
use neongammon_engine::{CubeOwner, routing::RoutingManifest};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

/// The SGF format alone cannot establish that beavers were disabled.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Session {
    sgf: String,
    beavers: bool,
    uncapped: bool,
    catalog_sha256: Option<String>,
}

#[derive(Default, Serialize)]
struct Coverage {
    games: usize,
    events: usize,
    doubles: usize,
    takes: usize,
    drops: usize,
    resignations: usize,
    unavailable: usize,
    other_routes: usize,
    higher_owned: usize,
    centered: usize,
    owned: usize,
    actually_doubled: usize,
    changed: usize,
    changed_on_played_doubles: usize,
    stage11r_offer_differences: usize,
    original_offer_differences: usize,
    corrected_offer_differences: usize,
    response_differences: usize,
}

fn replay(session: Session, counts: &mut Coverage) -> Result<Vec<(Value, bool)>> {
    let mut cases = Vec::new();
    ensure!(
        session.uncapped && !session.beavers,
        "Unverified money rules"
    );
    // Setup nodes can reset the board or the cube without a played event.
    for node in crate::import::sgf::parse_trees(&session.sgf)?
        .iter()
        .flatten()
    {
        ensure!(
            ["AE", "AB", "AW", "CV", "CP", "CO", "PL"]
                .iter()
                .all(|k| !node.contains_key(*k)),
            "Setup in a recorded game"
        );
    }
    let prepared = PreparedMatch::parse(&session.sgf)?;
    let routes = RoutingManifest::stage11_phased();
    let mut catalog = Sha256::new();
    for game in prepared.0 {
        ensure!(
            game.cube_rule == EvaluationCubeRule::Standard && !game.cubeless_money,
            "Unsupported cube rule"
        );
        counts.games += 1;
        let mut turn = 0;
        for event in game.events {
            counts.events += 1;
            catalog.update(format!(
                "{} {} {} {} {} {}\n",
                event.game_no,
                event.move_no,
                event.kind,
                event.player,
                event.position_id,
                event.match_id
            ));
            let id = ids::MatchId::decode(&event.match_id).context("Invalid event")?;
            ensure!(
                id.get(ids::Field::LENGTH) == 0 && id.get(ids::Field::NO_JACOBY) == 0,
                "Expected Jacoby money"
            );
            let doubled = match (event.kind, event.notation.as_str()) {
                ("checker", _) => false,
                ("cube", "Double") => {
                    counts.doubles += 1;
                    true
                }
                ("cube", "Take") => {
                    counts.takes += 1;
                    continue;
                }
                ("cube", "Drop") => {
                    counts.drops += 1;
                    continue;
                }
                ("resign", _) => {
                    counts.resignations += 1;
                    continue;
                }
                _ => anyhow::bail!("Unexpected event"),
            };
            // A take leaves the original doubler on roll with an opponent-owned cube.
            // That checker event cannot contribute a second offer.
            let before = turn;
            turn += usize::from(!doubled);
            if before == 0 {
                ensure!(
                    !doubled && event.board == initial_board(),
                    "Expected an opening roll"
                );
                continue;
            }
            if !id.can_double(event.player) {
                ensure!(!doubled, "Illegal recorded offer");
                counts.unavailable += 1;
                continue;
            }
            let mid = ids::hide_dice(&event.match_id).context("Invalid pre-roll context")?;
            let context = Context::decode(&mid)?;
            ensure!(
                context.player == event.player && !context.pending_double && context.dice == [0, 0],
                "Invalid offer perspective"
            );
            let board = context.board(&event.position_id, &mid)?;
            ensure!(
                board == to_neongammon(event.board.as_slice().try_into()?, event.player),
                "Inconsistent position"
            );
            if !(1..=16).contains(&routes.select(&board)) {
                counts.other_routes += 1;
                continue;
            }
            let owner = match (context.cube_owner, context.cube_value) {
                (CubeOwner::Centered, 1) => {
                    counts.centered += 1;
                    counts.actually_doubled += usize::from(doubled);
                    "centered"
                }
                (CubeOwner::Player, 2) => {
                    counts.owned += 1;
                    "player"
                }
                (CubeOwner::Player, 4..) => {
                    counts.higher_owned += 1;
                    continue;
                }
                _ => anyhow::bail!("Unexpected cube state"),
            };
            cases.push((
                json!({"game":counts.games,"turn":before,"board":board,"dice":null,
                "cube_owner":owner,"cube_value":context.cube_value,"beaver":false}),
                doubled,
            ));
        }
    }
    if let Some(expected) = session.catalog_sha256 {
        ensure!(
            format!("{:x}", catalog.finalize()) == expected,
            "Source and saved event IDs differ"
        );
    }
    Ok(cases)
}

#[test]
fn take_transfers_the_cube_and_drop_ends_play() -> Result<()> {
    let source =
        "(;GM[6]MI[length:0]RU[Jacoby];W[31hefe];B[double];W[take];B[42qusu];W[double];B[drop])";
    let mut counts = Coverage::default();
    let cases = replay(session(source), &mut counts)?;
    assert_eq!(cases.len(), 2);
    for ((row, played), (turn, owner)) in cases.iter().zip([(1, "centered"), (2, "player")]) {
        assert!(*played && row["dice"].is_null());
        assert_eq!(row["turn"], turn);
        assert_eq!(row["cube_owner"], owner);
    }
    assert_eq!((counts.takes, counts.drops, counts.unavailable), (1, 1, 1));
    Ok(())
}

fn session(sgf: &str) -> Session {
    Session {
        sgf: sgf.to_owned(),
        beavers: false,
        uncapped: true,
        catalog_sha256: None,
    }
}

#[test]
fn implicit_offer_and_rule_controls() -> Result<()> {
    let source = "(;GM[6]MI[length:0]RU[Jacoby];W[31hefe];B[42qusu])";
    let mut counts = Coverage::default();
    let offers = replay(session(source), &mut counts)?;
    assert_eq!(offers.len(), 1);
    let (row, played) = &offers[0];
    assert!(!played && row["dice"].is_null() && row["cube_value"] == 1);
    assert_eq!(counts.centered, 1);
    for input in [
        session(&source.replace("length:0", "length:5")),
        session(&source.replace("RU[Jacoby]", "")),
        session(&source.replace("Jacoby", "NoCube")),
        session(&source.replace("GM[6]", "GM[6]CV[1]")),
        Session {
            catalog_sha256: Some("wrong".to_owned()),
            ..session(source)
        },
        session(&source.replace("GM[6]", "GM[6]BTMAXCUBE[4]")),
        Session {
            beavers: true,
            ..session(source)
        },
        Session {
            uncapped: false,
            ..session(source)
        },
    ] {
        assert!(replay(input, &mut Coverage::default()).is_err());
    }
    Ok(())
}

#[derive(Deserialize)]
struct Answer {
    key: Value,
    picks: [[bool; 2]; 2],
    native: [bool; 2],
    candidate: [bool; 2],
}

fn compare(
    cases: Vec<(Value, bool)>,
    counts: &mut Coverage,
    mut input: impl Write,
    output: impl BufRead,
) -> Result<()> {
    let mut digest = Sha256::new();
    let mut answers = output.lines();
    for (case, played) in cases {
        writeln!(input, "{case}")?;
        let answer: Answer = serde_json::from_str(&answers.next().context("Missing answer")??)?;
        ensure!(
            answer.key == json!([case["game"], case["turn"], case["cube_owner"]]),
            "Misaligned answer"
        );
        let [base, original] = answer.picks;
        let changed = original[0] != answer.candidate[0];
        let centered = case["cube_owner"] == "centered";
        ensure!(
            changed == (centered && !original[0] && !original[1])
                && original[1] == answer.candidate[1],
            "Unexpected policy change"
        );
        // Allow an independent history archive to check every offer, including holds.
        let key = json!([
            case["game"],
            case["turn"],
            case["cube_value"],
            case["board"],
            played,
            changed
        ]);
        digest.update(format!("{key}\n"));
        counts.changed += usize::from(changed);
        counts.changed_on_played_doubles += usize::from(changed && played);
        counts.response_differences += usize::from(original[1] != answer.native[1]);
        if centered {
            counts.stage11r_offer_differences += usize::from(base[0] != answer.native[0]);
            counts.original_offer_differences += usize::from(original[0] != answer.native[0]);
            counts.corrected_offer_differences +=
                usize::from(answer.candidate[0] != answer.native[0]);
        }
    }
    drop(input);
    ensure!(answers.next().is_none(), "Extra answer");
    if let Ok(expected) = std::env::var("NEONDOJO_EXPECTED_CASES") {
        ensure!(
            format!("{:x}", digest.finalize()) == expected,
            "Unexpected offer sequence"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires verified sessions on stdin and the stage12_cash example"]
fn recorded_stage12_offers() -> Result<()> {
    let binary = std::env::var_os("NEONDOJO_STAGE12_CASH").context("Missing stage12_cash")?;
    let mut counts = Coverage::default();
    let mut cases = Vec::new();
    for line in std::io::stdin().lock().lines() {
        let session = serde_json::from_str(&line?).context("Invalid session")?;
        cases.extend(
            replay(session, &mut counts)
                .map_err(|_| anyhow::anyhow!("Check session rules, replay and catalog IDs"))?,
        );
    }
    ensure!(counts.centered > 0, "No eligible centered offers");
    let mut child = Command::new(binary)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let input = child.stdin.take().unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let result = compare(cases, &mut counts, input, output);
    let status = child.wait()?;
    result?;
    ensure!(status.success(), "Incomplete replay");
    println!("{}", serde_json::to_string(&counts)?);
    Ok(())
}
