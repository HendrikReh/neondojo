//! Interpret the primary XGID and Best Action only. Comparable-position fields
//! describe other questions. Original note fields, templates and faces remain
//! available through the normal Anki accessors.
use super::template::Model;
use crate::{
    backgammon::{
        board::validate_active,
        ids::{self, Field, MatchId},
    },
    learning::{CardContent, CardSolution, CardSource},
    model::Position,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Xg2AnkiContext {
    pub xgid: String,
    /// The GNUbg Match ID carries Jacoby and Crawford. These two XGID rules
    /// are independent and cannot be encoded in it.
    pub beaver: bool,
    pub max_cube_value: i32,
}

struct Parsed {
    position: Position,
    context: Xg2AnkiContext,
    kind: &'static str,
}

fn player(value: &str) -> Option<i32> {
    match value {
        "1" => Some(0),
        "-1" => Some(1),
        _ => None,
    }
}

/// XG2 Help, "XGID", pp. 146–147. All board points, cube owner and scores
/// are absolute in the bottom player's orientation, even on the top's turn.
fn decode(xgid: &str, take_pass: bool) -> Option<Parsed> {
    if xgid.len() > 128 {
        return None;
    }
    let parts: [&str; 10] = xgid
        .strip_prefix("XGID=")?
        .split(':')
        .collect::<Vec<_>>()
        .try_into()
        .ok()?;
    let [
        points,
        exponent,
        owner,
        turn,
        roll,
        score_x,
        score_o,
        flags,
        length,
        limit,
    ] = parts;
    let mut board = [0; 26];
    if points.len() != board.len() {
        return None;
    }
    for (count, c) in board.iter_mut().zip(points.bytes()) {
        *count = match c {
            b'-' => 0,
            b'A'..=b'O' => i32::from(c - b'A' + 1),
            b'a'..=b'o' => -i32::from(c - b'a' + 1),
            _ => return None,
        };
    }
    validate_active(&board).ok()?;
    let on_roll = player(turn)?;
    let owner = if owner == "0" { 3 } else { player(owner)? };
    let exp: u32 = exponent.parse().ok()?;
    let limit: u32 = limit.parse().ok()?;
    let length: i32 = length.parse().ok()?;
    let flags: u8 = flags.parse().ok()?;
    let scores: [i32; 2] = [score_x.parse().ok()?, score_o.parse().ok()?];
    if exp > limit
        || limit > 15
        || !(0..32768).contains(&length)
        || scores
            .iter()
            .any(|s| !(0..32768).contains(s) || (length > 0 && *s >= length))
        || (exp == 0 && owner != 3)
        || flags > if length > 0 { 1 } else { 3 }
    {
        return None;
    }
    let crawford = length > 0 && flags == 1;
    if crawford && (exp != 0 || !scores.contains(&(length - 1))) {
        return None;
    }
    let jacoby = length == 0 && flags & 1 != 0;
    let (kind, dice) = match roll.as_bytes() {
        b"D" => ("cube_response", [0, 0]),
        b"00" if take_pass => ("cube_response", [0, 0]),
        b"00" => ("cube_offer", [0, 0]),
        [a @ b'1'..=b'6', b @ b'1'..=b'6'] if !take_pass => {
            ("checker", [i32::from(a - b'0'), i32::from(b - b'0')])
        }
        _ => return None,
    };
    let mut match_id = MatchId::decode(&ids::match_id(
        length,
        scores,
        1 << exp,
        owner,
        crawford,
        jacoby,
        on_roll,
        dice,
    ))?;
    if kind != "checker" && (!match_id.can_double(on_roll) || exp == limit) {
        return None;
    }
    let actor = if kind == "cube_response" {
        match_id.set(Field::DOUBLED, 1);
        match_id.set(Field::TURN, 1 - on_roll);
        1 - on_roll
    } else {
        on_roll
    };
    Some(Parsed {
        position: Position {
            cube_enabled: Some(limit > 0),
            id: Uuid::nil(),
            match_uuid: Uuid::nil(),
            ordinal: 0,
            game_no: 1,
            ply: 1,
            player: actor,
            dice: dice.to_vec(),
            board: board.to_vec(),
            position_id: ids::position_id(&board, on_roll),
            gnubg_match_id: match_id.encode(),
            notation: String::new(),
        },
        context: Xg2AnkiContext {
            xgid: xgid.into(),
            beaver: length == 0 && flags & 2 != 0,
            max_cube_value: 1 << limit,
        },
        kind,
    })
}

fn cube_action(kind: &str, text: &str) -> Option<&'static str> {
    let lower = text.to_ascii_lowercase();
    let (offer, response) = lower.split_once('/').unwrap_or((&lower, &lower));
    if kind == "cube_response" {
        return match response.trim() {
            "take" => Some("take"),
            "drop" | "pass" => Some("drop"),
            _ => None,
        };
    }
    match offer.trim() {
        "double" | "redouble" => Some("double"),
        "no double" | "no redouble" | "too good to double" | "too good to redouble" => {
            Some("no double")
        }
        _ => None,
    }
}

pub(super) fn recognize(model: &Model, raw: &str, tags: &str) -> Option<CardContent> {
    if !model
        .name
        .split('[')
        .next()?
        .trim()
        .eq_ignore_ascii_case("Backgammon Position")
    {
        return None;
    }
    let fields = model.fields(raw);
    let get = |k: &str| fields.get(k).copied().unwrap_or("").trim();
    if !fields.contains_key("XG2Anki Info") {
        return None;
    }
    let take_pass = tags
        .split_ascii_whitespace()
        .any(|t| t.eq_ignore_ascii_case("X2A::ActionType::Cube::TP"));
    let Parsed {
        position,
        context,
        kind,
    } = decode(get("XGID"), take_pass)?;
    let raw_best = get("Best Action");
    if raw_best.len() > 160 {
        return None;
    }
    let best = if kind == "checker" {
        crate::move_assessments::after_play(&position, raw_best)?;
        raw_best
    } else {
        cube_action(kind, raw_best)?
    };
    let played = get("Action Done");
    let mut decision = crate::match_analysis::unavailable_decision(
        position.player,
        if kind == "checker" { "checker" } else { "cube" },
        played,
    );
    best.clone_into(&mut decision.best);
    decision.dice = (kind == "checker").then(|| [position.dice[0], position.dice[1]]);
    Some(CardContent {
        kind: kind.into(),
        players: [get("Player's Name").into(), get("Opponent's Name").into()],
        prompt: String::new(),
        source: CardSource {
            kind: "xg2anki".into(),
            xg2anki: Some(context),
            job_id: None,
            analysis_id: None,
            imported_analysis_id: None,
            match_id: Uuid::nil(),
            position_id: None,
            game_no: 1,
            decision_no: None,
        },
        solution: CardSolution {
            imported_best_action: Some(raw_best.into()),
            engine: "XG2Anki".into(),
            plies: None,
            candidates: vec![],
            imported: None,
            decision: Some(decision),
        },
        played: played.into(),
        position,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn published_xg_reference_position() {
        // XG 2 Help's worked example: top to play 6-3, bottom owns a 2-cube,
        // score 0–0 to 3, bottom and top pip counts 132 and 142.
        let parsed = decode("XGID=-a-B--E-B-a-dDB--b-bcb----:1:1:-1:63:0:0:0:3:8", false).unwrap();
        let p = parsed.position;
        assert_eq!(
            crate::backgammon::board::pip_counts(p.board.as_slice().try_into().unwrap()),
            [132, 142]
        );
        assert_eq!((p.player, p.dice), (1, vec![6, 3]));
        let m = MatchId::decode(&p.gnubg_match_id).unwrap();
        assert_eq!(
            (
                m.get(Field::CUBE_OWNER),
                m.get(Field::CUBE_LOG2),
                m.get(Field::LENGTH)
            ),
            (0, 1, 3)
        );
        assert_eq!(parsed.context.max_cube_value, 256);
    }

    #[test]
    fn cube_response_keeps_the_doubler_on_roll_and_the_responder_on_turn() {
        let model = serde_json::from_value(serde_json::json!({
            "name": "Backgammon Position [Test]", "type": 0, "css": "",
            "flds": (["XGID", "XG2Anki Info", "Best Action", "Action Done",
                      "Player's Name", "Opponent's Name"]).into_iter().enumerate()
                .map(|(ord, name)| serde_json::json!({"ord": ord, "name": name}))
                .collect::<Vec<_>>(),
            "tmpls": [],
        }))
        .unwrap();
        let board = [
            0, -1, 0, 2, 0, 0, 5, 0, 2, 0, -1, 0, -4, 4, 2, 0, 0, -2, 0, -2, -3, -2, 0, 0, 0, 0,
        ];
        for (doubler, turn, roll, tag, action, best, position_id, match_id) in [
            (
                0,
                "1",
                "D",
                "",
                "Double / Take",
                "take",
                "2M3gCSCMz+ANAA",
                "ARngACAAIAAE",
            ),
            (
                1,
                "-1",
                "00",
                "X2A::ActionType::Cube::TP",
                "Redouble / Pass",
                "drop",
                "jM/gDQDYzeAJIA",
                "URHgACAAIAAE",
            ),
        ] {
            let raw = [
                &format!("XGID=-a-B--E-B-a-dDB--b-bcb----:1:{turn}:{turn}:{roll}:2:4:0:7:8"),
                "Generated context",
                action,
                best,
                "Bottom",
                "Top",
            ]
            .join("\x1f");
            let card = recognize(&model, &raw, tag).unwrap();
            let position = card.position;
            let responder = 1 - doubler;
            assert_eq!(card.kind, "cube_response");
            assert_eq!(card.players, ["Bottom", "Top"]);
            assert_eq!(position.player, responder);
            assert_eq!(position.dice, [0, 0]);
            assert_eq!(position.board, board);
            assert_eq!(position.position_id, position_id);
            assert_eq!(position.gnubg_match_id, match_id);
            assert_eq!(ids::decode_board(position_id, match_id).unwrap(), board);
            let m = MatchId::decode(match_id).unwrap();
            assert_eq!(m.get(Field::ON_ROLL), doubler);
            assert_eq!(m.get(Field::TURN), responder);
            assert_eq!(m.get(Field::DOUBLED), 1);
            assert_eq!(m.get(Field::CUBE_OWNER), doubler);
            let decision = card.solution.decision.unwrap();
            assert_eq!(decision.best, best);
            assert_eq!(decision.player, responder);
        }
    }

    #[test]
    fn original_card_remains_available_for_unrecognized_context() {
        let board = "XGID=-b----E-C---eE---c-e----B-";
        for suffix in [
            ":0:0:1:79:0:0:0:0:10",
            ":1:1:1:00:0:0:3:0:0",
            ":0:0:1:31:8:2:0:7:10",
            ":0:0:1:31:0:0:4:0:10",
            ":0:0:1:31:0:0:0:7:99",
            ":0:0:1:R:0:0:3:0:10",
        ] {
            assert!(decode(&format!("{board}{suffix}"), false).is_none());
        }
    }
}
