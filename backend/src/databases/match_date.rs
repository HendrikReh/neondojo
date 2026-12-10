use chrono::NaiveDate;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

/// A match date with either day or year precision, serialized as ISO text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct MatchDate {
    // Year-only dates sort before exact dates within their year.
    date: NaiveDate,
    exact: bool,
}

impl MatchDate {
    pub fn exact_date(self) -> Option<NaiveDate> {
        self.exact.then_some(self.date)
    }
}

impl From<NaiveDate> for MatchDate {
    fn from(date: NaiveDate) -> Self {
        Self { date, exact: true }
    }
}

impl FromStr for MatchDate {
    type Err = chrono::ParseError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.len() == 4 && value.bytes().all(|byte| byte.is_ascii_digit()) {
            let date = NaiveDate::parse_from_str(&format!("{value}-01-01"), "%Y-%m-%d")?;
            Ok(Self { date, exact: false })
        } else {
            NaiveDate::parse_from_str(value, "%Y-%m-%d").map(Self::from)
        }
    }
}

impl fmt::Display for MatchDate {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.exact {
            self.date.fmt(out)
        } else {
            self.date.format("%Y").fmt(out)
        }
    }
}

impl TryFrom<String> for MatchDate {
    type Error = chrono::ParseError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<MatchDate> for String {
    fn from(date: MatchDate) -> Self {
        date.to_string()
    }
}

impl FromSql for MatchDate {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        value.as_str()?.parse().map_err(FromSqlError::other)
    }
}
