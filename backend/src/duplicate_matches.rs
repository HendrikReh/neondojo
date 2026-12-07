//! Duplicate match finder: library matches with the same played record.
//!
//! Two library matches are duplicates when they have the same match length and
//! the same sequence of checker decisions in every game: the board (Position
//! ID) with the roll and the match context seen from the player on roll (cube
//! value, cube ownership, Crawford, own and opposing score). The comparison is
//! independent of which side a source calls White and of the order in which it
//! records the dice, so it also recognizes one match imported from different
//! source formats. A group whose members all share the original-file SHA-256
//! consists of identical files.
//!
//! The record itself is defined once, by the database function
//! `played_record_fingerprint`, and stored in `matches.played_record_fingerprint`.
use crate::api::{ApiError, ApiResult, AppState};
use crate::databases::DatabaseMatch;
use crate::play::PAUSED_MATCHES_DATABASE_ID;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

mod sqlite;

const DEFAULT_GROUPS: i64 = 50;
const MAX_GROUPS: i64 = 100;
/// Listed members per group; `match_count` reports the full size.
pub const MAX_GROUP_ITEMS: i32 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuplicateMatchKind {
    /// Every member was imported from a byte-identical original file.
    IdenticalFiles,
    /// The members have the same moves but different original files, for
    /// example the same match in MAT and XG format.
    SameMoves,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DuplicateMatchGroup {
    pub kind: DuplicateMatchKind,
    /// Number of matches in the group, including any beyond `items`.
    pub match_count: i64,
    /// Up to 50 members, oldest library entry (lowest ID) first.
    pub items: Vec<DatabaseMatch>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DuplicateMatchPage {
    pub groups: Vec<DuplicateMatchGroup>,
    pub next_cursor: Option<String>,
    /// Duplicate groups in the scope, across all pages.
    pub total_groups: i64,
    /// Matches that belong to a duplicate group, across all pages.
    pub total_matches: i64,
}

#[derive(Debug, Default, Deserialize)]
pub struct DuplicateMatchQuery {
    /// Compare only matches in this database; omitted compares all library
    /// databases. Paused Matches and saved-position context are never included.
    pub database_id: Option<Uuid>,
    /// `next_cursor` of the previous page.
    pub after: Option<String>,
    /// Groups per page, 1–100 (default 50).
    pub limit: Option<i64>,
}




struct GroupRow {
    first_match_no: i64,
    ids: Vec<Uuid>,
    match_count: i64,
    identical_files: bool,
    total_groups: i64,
    total_matches: i64,
}


/// [`find`] on the store `state` runs on.
pub async fn find_in(state: &AppState, q: DuplicateMatchQuery) -> ApiResult<DuplicateMatchPage> {
    sqlite::find(state.library(), q).await
}

/// The page size and the cursor of a request.
fn page_request(q: &DuplicateMatchQuery) -> ApiResult<(i64, Option<i64>)> {
    let limit = q.limit.unwrap_or(DEFAULT_GROUPS);
    if !(1..=MAX_GROUPS).contains(&limit) {
        return Err(ApiError::invalid("limit must be between 1 and 100"));
    }
    let after = q
        .after
        .as_deref()
        .map(|cursor| {
            cursor
                .parse::<i64>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| ApiError::invalid("Invalid cursor"))
        })
        .transpose()?;
    Ok((limit, after))
}

/// A page of at most `limit` of the group `rows`, which hold one more row
/// when another page follows, with their listed `members` in group order.
fn page(rows: Vec<GroupRow>, limit: i64, members: Vec<DatabaseMatch>) -> DuplicateMatchPage {
    let (total_groups, total_matches) = rows
        .first()
        .map_or((0, 0), |row| (row.total_groups, row.total_matches));
    let more = rows.len() as i64 > limit;
    let rows = &rows[..rows.len().min(limit as usize)];
    let mut members = members.into_iter().peekable();
    let groups = rows
        .iter()
        .map(|row| DuplicateMatchGroup {
            kind: if row.identical_files {
                DuplicateMatchKind::IdenticalFiles
            } else {
                DuplicateMatchKind::SameMoves
            },
            match_count: row.match_count,
            items: std::iter::from_fn(|| members.next_if(|m| row.ids.contains(&m.id))).collect(),
        })
        .collect();
    DuplicateMatchPage {
        groups,
        next_cursor: more
            .then(|| rows.last().map(|row| row.first_match_no.to_string()))
            .flatten(),
        total_groups,
        total_matches,
    }
}


