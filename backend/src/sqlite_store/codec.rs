//! Explicit column codecs shared by every table of the SQLite library.
//!
//! | Rust value | SQLite column |
//! | --- | --- |
//! | [`Id`] (`Uuid`) | 16-byte `BLOB` |
//! | [`Micros`] (`DateTime<Utc>`) | `INTEGER`, signed microseconds since the Unix epoch |
//! | [`Flag`] (`bool`) | `INTEGER` 0 or 1; any other value is an error |
//! | [`Json<T>`] | `TEXT` holding compact JSON |
//! | [`Board`] | 26-byte `BLOB`, one signed checker count per point |
//! | [`Ids`], [`IdPairs`] | a parameter only: JSON text read with `json_each` |
//!
//! Microseconds match PostgreSQL `timestamptz` resolution, so a transferred
//! library keeps every instant exactly and keyset cursors stay comparable.

use chrono::{DateTime, Utc};
use rusqlite::{
    ToSql,
    types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, Value, ValueRef},
};
use serde::{Serialize, de::DeserializeOwned};
use uuid::Uuid;

fn invalid(message: impl Into<String>) -> FromSqlError {
    FromSqlError::Other(message.into().into())
}

/// A UUID stored as its 16 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub Uuid);

impl ToSql for Id {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::Borrowed(ValueRef::Blob(self.0.as_bytes())))
    }
}

impl FromSql for Id {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let bytes = value.as_blob()?;
        Uuid::from_slice(bytes)
            .map(Id)
            .map_err(|_| FromSqlError::InvalidBlobSize {
                expected_size: 16,
                blob_size: bytes.len(),
            })
    }
}

impl From<Uuid> for Id {
    fn from(id: Uuid) -> Self {
        Self(id)
    }
}

impl From<Id> for Uuid {
    fn from(id: Id) -> Self {
        id.0
    }
}

/// A list of UUIDs bound as one parameter: a JSON array of hex strings,
/// read with `SELECT unhex(value) FROM json_each(?)`. It stands in for
/// PostgreSQL's `= ANY($1::uuid[])`.
pub struct Ids<'a>(pub &'a [Uuid]);

impl Ids<'_> {
    pub(crate) fn json(&self) -> String {
        let hex: Vec<String> = self.0.iter().map(|id| id.simple().to_string()).collect();
        serde_json::to_string(&hex).expect("strings serialize")
    }
}

impl ToSql for Ids<'_> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::Owned(Value::Text(self.json())))
    }
}

/// Pairs of UUIDs bound as one parameter: a JSON object from hex string to
/// hex string, read with `SELECT unhex(key) AS old, unhex(value) AS new FROM
/// json_each(?)`. It stands in for PostgreSQL's `unnest($old, $new)`.
pub struct IdPairs<'a>(pub &'a std::collections::HashMap<Uuid, Uuid>);

impl ToSql for IdPairs<'_> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        let pairs: serde_json::Map<String, serde_json::Value> = self
            .0
            .iter()
            .map(|(old, new)| (old.simple().to_string(), new.simple().to_string().into()))
            .collect();
        Ok(ToSqlOutput::Owned(Value::Text(
            serde_json::Value::Object(pairs).to_string(),
        )))
    }
}

/// An instant stored as signed UTC microseconds since 1970-01-01T00:00:00Z.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Micros(pub DateTime<Utc>);

impl ToSql for Micros {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::Owned(Value::Integer(
            self.0.timestamp_micros(),
        )))
    }
}

impl FromSql for Micros {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let micros = value.as_i64()?;
        DateTime::from_timestamp_micros(micros)
            .map(Micros)
            .ok_or(FromSqlError::OutOfRange(micros))
    }
}

impl From<DateTime<Utc>> for Micros {
    fn from(instant: DateTime<Utc>) -> Self {
        Self(instant)
    }
}

impl From<Micros> for DateTime<Utc> {
    fn from(instant: Micros) -> Self {
        instant.0
    }
}

/// A boolean that refuses any stored integer other than 0 and 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flag(pub bool);

impl ToSql for Flag {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::Owned(Value::Integer(i64::from(self.0))))
    }
}

impl FromSql for Flag {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_i64()? {
            0 => Ok(Flag(false)),
            1 => Ok(Flag(true)),
            other => Err(FromSqlError::OutOfRange(other)),
        }
    }
}

/// A value stored as compact JSON text. SQL `NULL` is `Option<Json<T>>::None`;
/// the JSON literal `null` is `Json(None)` for an optional `T` or
/// `Json(serde_json::Value::Null)`. The two are never merged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Json<T>(pub T);

impl<T: Serialize> ToSql for Json<T> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        serde_json::to_string(&self.0)
            .map(|text| ToSqlOutput::Owned(Value::Text(text)))
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))
    }
}

impl<T: DeserializeOwned> FromSql for Json<T> {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        serde_json::from_str(value.as_str()?)
            .map(Json)
            .map_err(|error| FromSqlError::Other(error.into()))
    }
}

/// The 26 signed board entries of a position, one byte each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Board(pub [i8; 26]);

impl Board {
    /// Checked conversion from the `integer[]` shape used by the domain model.
    pub fn from_points(points: &[i32]) -> Result<Self, String> {
        let points: &[i32; 26] = points
            .try_into()
            .map_err(|_| format!("A board has 26 entries, found {}", points.len()))?;
        let mut board = [0i8; 26];
        for (slot, point) in board.iter_mut().zip(points) {
            *slot = i8::try_from(*point)
                .ok()
                .filter(|count| (-15..=15).contains(count))
                .ok_or_else(|| format!("Board entry {point} is outside -15..=15"))?;
        }
        Ok(Self(board))
    }

    pub fn points(&self) -> Vec<i32> {
        self.0.iter().map(|count| i32::from(*count)).collect()
    }
}

impl ToSql for Board {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::Owned(Value::Blob(
            self.0.iter().map(|count| *count as u8).collect(),
        )))
    }
}

impl FromSql for Board {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let bytes = value.as_blob()?;
        let bytes: &[u8; 26] = bytes
            .try_into()
            .map_err(|_| FromSqlError::InvalidBlobSize {
                expected_size: 26,
                blob_size: bytes.len(),
            })?;
        let board = bytes.map(|byte| byte as i8);
        if board.iter().any(|count| !(-15..=15).contains(count)) {
            return Err(invalid("Board entry outside -15..=15"));
        }
        Ok(Self(board))
    }
}

/// Reject non-finite numbers before they reach a `REAL` column. SQLite stores
/// NaN as `NULL` and would otherwise turn a bad value into a missing one.
pub fn finite(value: f64) -> Result<f64, String> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(format!("{value} is not a finite number"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use rusqlite::Connection;

    fn db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE t (v ANY) STRICT").unwrap();
        db
    }

    fn round_trip<T: ToSql + FromSql>(db: &Connection, value: &T) -> (T, String) {
        db.execute("DELETE FROM t", []).unwrap();
        db.execute("INSERT INTO t VALUES (?1)", [value]).unwrap();
        db.query_row("SELECT v, typeof(v) FROM t", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap()
    }

    #[test]
    fn ids_are_sixteen_byte_blobs() {
        let db = db();
        let id = Id(Uuid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef));
        assert_eq!(round_trip(&db, &id), (id, "blob".into()));
        let length: i64 = db
            .query_row("SELECT length(v) FROM t", [], |row| row.get(0))
            .unwrap();
        assert_eq!(length, 16);
        db.execute("UPDATE t SET v=x'0102'", []).unwrap();
        assert!(
            db.query_row("SELECT v FROM t", [], |row| row.get::<_, Id>(0))
                .is_err()
        );
    }

    #[test]
    fn instants_keep_microseconds_before_and_after_the_epoch() {
        let db = db();
        for instant in [
            Utc.with_ymd_and_hms(1969, 12, 31, 23, 59, 59).unwrap()
                + chrono::Duration::microseconds(999_999),
            Utc.timestamp_opt(0, 0).unwrap(),
            Utc.with_ymd_and_hms(2026, 3, 29, 1, 0, 0).unwrap() + chrono::Duration::microseconds(1),
            Utc.with_ymd_and_hms(2026, 10, 25, 0, 59, 59).unwrap()
                + chrono::Duration::microseconds(123_456),
        ] {
            let (read, kind) = round_trip(&db, &Micros(instant));
            assert_eq!((read.0, kind.as_str()), (instant, "integer"));
        }
        let stored: i64 = db
            .query_row("SELECT v FROM t", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stored, 1_792_889_999_123_456);
        // Integer order is chronological order, which keyset cursors rely on.
        assert!(
            Micros(Utc.timestamp_opt(-1, 0).unwrap()) < Micros(Utc.timestamp_opt(0, 1).unwrap())
        );
    }

    #[test]
    fn flags_reject_integers_other_than_zero_and_one() {
        let db = db();
        assert_eq!(round_trip(&db, &Flag(true)), (Flag(true), "integer".into()));
        assert_eq!(round_trip(&db, &Flag(false)).0, Flag(false));
        db.execute("UPDATE t SET v=2", []).unwrap();
        assert!(
            db.query_row("SELECT v FROM t", [], |row| row.get::<_, Flag>(0))
                .is_err()
        );
    }

    #[test]
    fn json_keeps_sql_null_apart_from_json_null() {
        let db = db();
        let value = Json(serde_json::json!({"tags": ["blitz", "prime"], "n": 2}));
        assert_eq!(round_trip(&db, &value), (value, "text".into()));
        let json_null = Json(serde_json::Value::Null);
        assert_eq!(round_trip(&db, &json_null), (json_null, "text".into()));
        db.execute("UPDATE t SET v=NULL", []).unwrap();
        let sql_null: Option<Json<serde_json::Value>> = db
            .query_row("SELECT v FROM t", [], |row| row.get(0))
            .unwrap();
        assert_eq!(sql_null, None);
        db.execute("UPDATE t SET v='{'", []).unwrap();
        assert!(
            db.query_row("SELECT v FROM t", [], |row| row
                .get::<_, Json<serde_json::Value>>(0))
                .is_err()
        );
    }

    #[test]
    fn boards_are_twenty_six_signed_bytes() {
        let db = db();
        let mut points = vec![0i32; 26];
        points[0] = -15;
        points[6] = 5;
        points[25] = 15;
        let board = Board::from_points(&points).unwrap();
        let (read, kind) = round_trip(&db, &board);
        assert_eq!((read.points(), kind.as_str()), (points.clone(), "blob"));
        assert!(Board::from_points(&points[..25]).is_err());
        points[3] = 16;
        assert!(Board::from_points(&points).is_err());
        db.execute("UPDATE t SET v=zeroblob(25)", []).unwrap();
        assert!(
            db.query_row("SELECT v FROM t", [], |row| row.get::<_, Board>(0))
                .is_err()
        );
        db.execute("UPDATE t SET v=x'10' || zeroblob(25)", [])
            .unwrap();
        assert!(
            db.query_row("SELECT v FROM t", [], |row| row.get::<_, Board>(0))
                .is_err()
        );
    }

    #[test]
    fn non_finite_numbers_are_refused() {
        assert_eq!(finite(-0.25), Ok(-0.25));
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(finite(value).is_err());
        }
    }
}
