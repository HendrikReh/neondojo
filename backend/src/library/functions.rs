//! SQL functions used by the main library schema.
//!
//! They replace the PostgreSQL functions `position_browser_context`,
//! `checker_pips` and `imported_analysis_has_values`; `nd_uuid` prints a
//! UUID the way PostgreSQL's `::text` does, for the analysis ids of views. Generated columns and
//! indexes store their results, so a change in behavior needs a schema
//! version that rebuilds those columns and indexes.

use crate::sqlite_store::functions::{self as store_functions, SCHEMA_FUNCTION};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rusqlite::{Connection, types::ValueRef};
use serde_json::Value;

/// Analysis id of the placeholder XG writes for a decision it never analysed.
const EMPTY_XG_ANALYSIS: &str = "b86cd1b0-4d12-80e6-86ba-511a59c022f0";

/// The match context the position browser filters on, decoded from a GNUbg
/// Match ID: `[first score, second score, Crawford, cube value, cube owner]`.
/// The cube owner is 0 or 1, or -1 for a centered cube.
///
/// `None` for anything that is not the Match ID of a game in progress with
/// rolled dice.
pub fn match_context(match_id: &str) -> Option<[i64; 5]> {
    let text = match_id.as_bytes();
    let alphabet = |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/');
    if text.len() != 12 || !text.iter().all(alphabet) {
        return None;
    }
    let data: [u8; 9] = STANDARD.decode(text).ok()?.try_into().ok()?;
    // Fields are little-endian bit ranges that may cross byte boundaries.
    let bits = |offset: usize, width: usize| -> i64 {
        (0..width).fold(0, |value, n| {
            let bit = offset + n;
            value | (i64::from((data[bit / 8] >> (bit % 8)) & 1) << n)
        })
    };
    let playing = bits(8, 3) == 1;
    let rolled = (1..=6).contains(&bits(15, 3)) && (1..=6).contains(&bits(18, 3));
    let owner = bits(4, 2);
    if !playing || !rolled || owner == 2 {
        return None;
    }
    Some([
        bits(36, 15),
        bits(51, 15),
        bits(7, 1),
        1 << bits(0, 4),
        if owner == 3 { -1 } else { owner },
    ])
}

/// Pip count of one side of a stored board. Side 0 owns the positive entries
/// and counts from index 0; the other side owns the negative entries and
/// counts from index 25.
pub fn checker_pips(board: &[u8], side: i64) -> i64 {
    board
        .iter()
        .take(26)
        .enumerate()
        .map(|(index, entry)| {
            let checkers = i64::from(*entry as i8);
            if side == 0 {
                index as i64 * checkers.max(0)
            } else {
                (25 - index as i64) * (-checkers).max(0)
            }
        })
        .sum()
}

// The helpers below follow PostgreSQL's lax JSON path mode, which the
// original function used: an accessor applied to an array applies to its
// elements, and a filter on an array tests its elements.

/// `.key`
fn member<'a>(items: &[&'a Value], key: &str) -> Vec<&'a Value> {
    let mut found = Vec::new();
    for item in items {
        match item {
            Value::Object(_) => found.extend(item.get(key)),
            Value::Array(elements) => found.extend(
                elements
                    .iter()
                    .filter(|element| element.is_object())
                    .filter_map(|element| element.get(key)),
            ),
            _ => {}
        }
    }
    found
}

/// `[*]`
fn elements<'a>(items: &[&'a Value]) -> Vec<&'a Value> {
    let mut found = Vec::new();
    for item in items {
        match item {
            Value::Array(elements) => found.extend(elements),
            other => found.push(other),
        }
    }
    found
}

/// `.*`
fn members<'a>(items: &[&'a Value]) -> Vec<&'a Value> {
    let mut found = Vec::new();
    for item in items {
        match item {
            Value::Object(object) => found.extend(object.values()),
            Value::Array(elements) => found.extend(
                elements
                    .iter()
                    .filter_map(Value::as_object)
                    .flat_map(|object| object.values()),
            ),
            _ => {}
        }
    }
    found
}

/// `.**`: every item together with everything nested inside it.
fn descendants<'a>(items: &[&'a Value]) -> Vec<&'a Value> {
    let mut found = Vec::new();
    let mut pending: Vec<&Value> = items.to_vec();
    while let Some(item) = pending.pop() {
        found.push(item);
        match item {
            Value::Object(object) => pending.extend(object.values()),
            Value::Array(elements) => pending.extend(elements),
            _ => {}
        }
    }
    found
}

/// `? (test)`
fn any(items: &[&Value], test: impl Fn(&Value) -> bool) -> bool {
    items.iter().any(|item| match item {
        Value::Array(elements) => elements.iter().any(&test),
        other => test(other),
    })
}

fn number(items: &[&Value]) -> bool {
    any(items, Value::is_number)
}

fn non_negative(items: &[&Value]) -> bool {
    any(items, |value| value.as_f64().is_some_and(|n| n >= 0.0))
}

/// Whether an imported analysis carries at least one evaluation: an equity,
/// a probability, an equity loss or a cube value. Decisions without values
/// stay in the library but are not reviewable.
pub fn analysis_has_values(data: &Value) -> bool {
    let root = [data];
    let candidates = elements(&member(&root, "candidates"));
    let raw = member(&root, "raw");
    let cube = member(&root, "cube");
    let valued = number(&member(&candidates, "equity"))
        || number(&members(&member(&candidates, "probabilities")))
        || number(&member(&raw, "best_equity"))
        || non_negative(&member(&raw, "equity_loss"))
        || [
            "no_double",
            "double_take",
            "double_pass",
            "cubeful_take_value",
        ]
        .iter()
        .any(|key| number(&member(&cube, key)))
        || non_negative(&member(&cube, "equity_loss"))
        || number(&members(&member(&cube, "probabilities")))
        || number(&descendants(&member(&cube, "source")));
    valued && !is_empty_xg_analysis(data)
}

fn is_empty_xg_analysis(data: &Value) -> bool {
    let zero = |value: Option<&Value>| value.and_then(Value::as_f64) == Some(0.0);
    let raw = data.get("raw");
    let raw = |key: &str| raw.and_then(|raw| raw.get(key));
    data.get("engine").and_then(Value::as_str) == Some("Unknown")
        && data.get("method").and_then(Value::as_str) == Some("unknown")
        && data.get("depth") == Some(&Value::Null)
        && raw("analysis_id").and_then(Value::as_str) == Some(EMPTY_XG_ANALYSIS)
        && raw("currency") == Some(&Value::Null)
        && zero(raw("best_equity"))
        && zero(raw("equity_loss"))
}

/// Accumulate in move ID order using the same f64 additions as RatingHistory.
/// SQLite sum() can round differently. No checker rows must yield NULL.
struct CheckerLoss;

impl rusqlite::functions::Aggregate<f64, Option<f64>> for CheckerLoss {
    fn init(&self, _: &mut rusqlite::functions::Context<'_>) -> rusqlite::Result<f64> {
        Ok(0.)
    }
    fn step(
        &self,
        ctx: &mut rusqlite::functions::Context<'_>,
        total: &mut f64,
    ) -> rusqlite::Result<()> {
        *total += ctx.get::<f64>(0)?;
        Ok(())
    }
    fn finalize(
        &self,
        _: &mut rusqlite::functions::Context<'_>,
        total: Option<f64>,
    ) -> rusqlite::Result<Option<f64>> {
        Ok(total)
    }
}

/// Register every function the main library schema uses on `db`.
pub fn register(db: &Connection) -> rusqlite::Result<()> {
    store_functions::register(db)?;
    crate::match_analysis::xg::sqlite::register(db)?;
    db.create_scalar_function("nd_valid_rating_profile", 4, SCHEMA_FUNCTION, |ctx| {
        let (Ok(method), Ok(profile), Ok(engine), Ok(plies)) = (
            ctx.get_raw(0).as_str(),
            ctx.get_raw(1).as_str(),
            ctx.get_raw(2).as_str(),
            ctx.get::<i32>(3),
        ) else {
            return Ok(false);
        };
        Ok(crate::match_analysis::valid_rating_profile(
            method, profile, engine, plies,
        ))
    })?;
    db.create_scalar_function("nd_rating_profile", 1, SCHEMA_FUNCTION, |ctx| {
        Ok(ctx.get::<Option<String>>(0)?.map(|s| {
            crate::player_insights::rating_profile_id(&s)
                .into_bytes()
                .to_vec()
        }))
    })?;
    db.create_aggregate_function(
        "nd_checker_loss",
        1,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8,
        CheckerLoss,
    )?;
    db.create_scalar_function("nd_annotation_tag", 1, SCHEMA_FUNCTION, |context| {
        let tag = context.get::<Option<String>>(0)?;
        Ok(tag.as_deref().map(crate::annotations::tag_spelling))
    })?;
    // nd_match_context(match_id, n) -> the n-th entry, counted from 1.
    db.create_scalar_function("nd_match_context", 2, SCHEMA_FUNCTION, |context| {
        let (ValueRef::Text(match_id), ValueRef::Integer(n)) =
            (context.get_raw(0), context.get_raw(1))
        else {
            return Ok(None);
        };
        Ok(std::str::from_utf8(match_id)
            .ok()
            .and_then(match_context)
            .zip(usize::try_from(n).ok())
            .and_then(|(entries, n)| entries.get(n.checked_sub(1)?).copied()))
    })?;
    // nd_checker_pips(board, side) -> pips; NULL for anything but a board.
    db.create_scalar_function("nd_checker_pips", 2, SCHEMA_FUNCTION, |context| {
        Ok(match (context.get_raw(0), context.get_raw(1)) {
            (ValueRef::Blob(board), ValueRef::Integer(side)) if board.len() == 26 => {
                Some(checker_pips(board, side))
            }
            _ => None,
        })
    })?;
    // nd_uuid(blob) -> the UUID as PostgreSQL prints it; NULL for anything else.
    db.create_scalar_function("nd_uuid", 1, SCHEMA_FUNCTION, |context| {
        Ok(match context.get_raw(0) {
            ValueRef::Blob(bytes) => uuid::Uuid::from_slice(bytes)
                .ok()
                .map(|id| id.hyphenated().to_string()),
            _ => None,
        })
    })?;
    // nd_analysis_has_values(json) -> 0 or 1, also for NULL and invalid JSON.
    db.create_scalar_function("nd_analysis_has_values", 1, SCHEMA_FUNCTION, |context| {
        Ok(match context.get_raw(0) {
            ValueRef::Text(json) => {
                serde_json::from_slice::<Value>(json).is_ok_and(|data| analysis_has_values(&data))
            }
            _ => false,
        })
    })
}
