//! Notes on the SQLite library.
//!
//! Tags are a JSON array; a tag filter reads it with `json_each`, and the
//! note search scans `search_text` with `LIKE`, where PostgreSQL uses a GIN
//! and a trigram index. The search text is written with the note, as
//! PostgreSQL's `annotations_search_text` trigger does. The library has one
//! writer, so the parent row PostgreSQL locks during a save cannot be deleted
//! before the save commits.

use super::{
    ANNOTATION_MATCH_JOIN_SQL, ANNOTATION_MATCH_UUID_EXPR, Annotation, AnnotationHit,
    AnnotationKind, AnnotationPage, AnnotationUpdate,
};
use crate::{
    domain_error::DomainError,
    library::derived,
    sqlite_store::{
        Store,
        codec::{Id, Json, Micros},
        sql::{Sql, uuid},
    },
};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use uuid::Uuid;

const COLUMNS: &str = "id, target_kind, target_id, tags, comment, version, updated_at";

fn kind(row: &Row<'_>, at: usize) -> rusqlite::Result<AnnotationKind> {
    AnnotationKind::parse(&row.get::<_, String>(at)?)
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(at, Type::Text, error.into()))
}

fn annotation(row: &Row<'_>) -> rusqlite::Result<Annotation> {
    Ok(Annotation {
        id: Some(row.get::<_, Id>(0)?.0),
        target_kind: kind(row, 1)?,
        target_id: row.get::<_, Id>(2)?.0,
        tags: row.get::<_, Json<Vec<String>>>(3)?.0,
        comment: row.get(4)?,
        version: row.get(5)?,
        updated_at: Some(row.get::<_, Micros>(6)?.0),
    })
}

/// [`canonical_target`](super::canonical_target): a checker move's note is
/// its position's note.
fn canonical_target(
    db: &Connection,
    kind: AnnotationKind,
    id: Uuid,
) -> rusqlite::Result<(AnnotationKind, Uuid)> {
    if kind == AnnotationKind::Move {
        let position = db
            .query_row(
                "SELECT position_uuid FROM match_moves WHERE id = ?1 AND kind = 'checker'",
                [Id(id)],
                |row| row.get::<_, Option<Id>>(0),
            )
            .optional()?
            .flatten();
        if let Some(position) = position {
            return Ok((AnnotationKind::Position, position.0));
        }
    }
    Ok((kind, id))
}

fn target_exists(db: &Connection, kind: AnnotationKind, id: Uuid) -> rusqlite::Result<bool> {
    let table = match kind {
        AnnotationKind::Match => "matches",
        AnnotationKind::Position => "positions",
        AnnotationKind::Game => "match_games",
        AnnotationKind::Move => "match_moves",
    };
    db.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE id = ?1)"),
        [Id(id)],
        |row| row.get(0),
    )
}

/// The note of a target, or an empty one at version zero.
fn note(db: &Connection, kind: AnnotationKind, id: Uuid) -> rusqlite::Result<Annotation> {
    let found = db
        .query_row(
            &format!("SELECT {COLUMNS} FROM annotations WHERE target_kind = ?1 AND target_id = ?2"),
            params![kind.as_str(), Id(id)],
            annotation,
        )
        .optional()?;
    Ok(found.unwrap_or(Annotation {
        id: None,
        target_kind: kind,
        target_id: id,
        tags: vec![],
        comment: String::new(),
        version: 0,
        updated_at: None,
    }))
}

pub(super) async fn load(
    library: &Store,
    kind: AnnotationKind,
    id: Uuid,
) -> Result<Annotation, DomainError> {
    library
        .read(move |db| {
            let (kind, id) = canonical_target(db, kind, id)?;
            if !target_exists(db, kind, id)? {
                return Err(DomainError::missing());
            }
            Ok(note(db, kind, id)?)
        })
        .await
}

/// Save a validated note at `update.expected_version`: zero creates it.
pub(super) async fn save(
    library: &Store,
    kind: AnnotationKind,
    id: Uuid,
    update: AnnotationUpdate,
) -> Result<Annotation, DomainError> {
    library
        .write(move |tx| {
            let (kind, id) = canonical_target(tx, kind, id)?;
            if !target_exists(tx, kind, id)? {
                return Err(DomainError::missing());
            }
            let now = Micros(tx.now());
            let tags = Json(&update.tags);
            let saved = if update.expected_version == 0 {
                let target = |wanted: AnnotationKind| (kind == wanted).then_some(Id(id));
                tx.query_row(
                    &format!(
                        "INSERT INTO annotations (id, match_uuid, position_uuid, game_uuid,
                             move_uuid, tags, comment, version, updated_at, search_text)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8, {})
                         ON CONFLICT (target_kind, target_id) DO NOTHING
                         RETURNING {COLUMNS}",
                        derived::annotation_search_text("?7", "?6"),
                    ),
                    params![
                        Id(Uuid::new_v4()),
                        target(AnnotationKind::Match),
                        target(AnnotationKind::Position),
                        target(AnnotationKind::Game),
                        target(AnnotationKind::Move),
                        tags,
                        update.comment,
                        now,
                    ],
                    annotation,
                )
                .optional()?
            } else {
                tx.query_row(
                    &format!(
                        "UPDATE annotations SET tags = ?1, comment = ?2, version = version + 1,
                             updated_at = ?3, search_text = {}
                         WHERE target_kind = ?4 AND target_id = ?5 AND version = ?6
                         RETURNING {COLUMNS}",
                        derived::annotation_search_text("?2", "?1"),
                    ),
                    params![
                        tags,
                        update.comment,
                        now,
                        kind.as_str(),
                        Id(id),
                        update.expected_version
                    ],
                    annotation,
                )
                .optional()?
            };
            saved.ok_or_else(|| DomainError::conflict("Annotation changed; reload before saving"))
        })
        .await
}

/// The saved position and move notes of one game of a match.
pub(super) async fn game_moves(
    library: &Store,
    match_id: Uuid,
    game_no: i32,
) -> Result<Vec<Annotation>, DomainError> {
    library
        .read(move |db| {
            if crate::play::review_blocked(db, match_id)? {
                return Err(DomainError::invalid(
                    "Complete the competition match before requesting analysis",
                ));
            }
            let exists: bool = db.query_row(
                "SELECT EXISTS (SELECT 1 FROM match_games WHERE match_uuid = ?1 AND game_no = ?2)",
                params![Id(match_id), game_no],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(DomainError::missing());
            }
            Ok(db
                .prepare(&format!(
                    "SELECT {COLUMNS} FROM annotations
                     WHERE position_uuid IN (SELECT id FROM positions
                             WHERE match_uuid = ?1 AND game_no = ?2)
                         OR move_uuid IN (SELECT id FROM match_moves
                             WHERE match_uuid = ?1 AND game_no = ?2)
                     ORDER BY target_kind, target_id"
                ))?
                .query_map(params![Id(match_id), game_no], annotation)?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}

/// The validated filters of a note search.
pub(super) struct Search {
    pub(super) pattern: Option<String>,
    pub(super) tag: Option<String>,
    pub(super) kind: Option<AnnotationKind>,
    pub(super) database_id: Option<Uuid>,
    pub(super) after: Option<Uuid>,
    pub(super) offset: Option<i64>,
    pub(super) limit: i64,
}

fn hit(row: &Row<'_>) -> rusqlite::Result<AnnotationHit> {
    Ok(AnnotationHit {
        id: row.get::<_, Id>(0)?.0,
        target_kind: kind(row, 1)?,
        target_id: row.get::<_, Id>(2)?.0,
        match_uuid: row.get::<_, Id>(3)?.0,
        filename: row.get(4)?,
        white: row.get(5)?,
        black: row.get(6)?,
        game_no: row.get(7)?,
        ply: row.get(8)?,
        tags: row.get::<_, Json<Vec<String>>>(9)?.0,
        comment_excerpt: row.get(10)?,
        updated_at: row.get::<_, Micros>(11)?.0,
    })
}

/// [`run_search_annotations`](super::run_search_annotations) on a library:
/// notes in id order, after a cursor or on a numbered page with its total.
pub(super) async fn search(library: &Store, search: Search) -> Result<AnnotationPage, DomainError> {
    library
        .read(move |db| {
            let mut filtered = Sql::default();
            filtered.push(&format!(
                "SELECT a.id, a.target_kind, a.target_id, m.id, m.filename, m.white, m.black,
                     coalesce(p.game_no, g.game_no, mv.game_no), coalesce(p.ply, mv.move_no),
                     a.tags, substr(a.comment, 1, 300), a.updated_at
                 FROM {ANNOTATION_MATCH_JOIN_SQL}
                 JOIN matches m ON m.id = {ANNOTATION_MATCH_UUID_EXPR} WHERE 1"
            ));
            if let Some(pattern) = search.pattern {
                let pattern = filtered.bind(pattern);
                filtered.push(&format!(" AND a.search_text LIKE {pattern} ESCAPE '\\'"));
            }
            if let Some(database_id) = search.database_id {
                let database_id = filtered.bind(uuid(database_id));
                filtered.push(&format!(" AND m.database_id = {database_id}"));
            }
            if let Some(tag) = search.tag {
                let tag = filtered.bind(tag);
                filtered.push(&format!(
                    " AND EXISTS (SELECT 1 FROM json_each(a.tags) t WHERE t.value = {tag})"
                ));
            }
            if let Some(kind) = search.kind {
                let kind = filtered.bind(kind.as_str().to_owned());
                filtered.push(&format!(" AND a.target_kind = {kind}"));
            }
            if let Some(after) = search.after {
                let after = filtered.bind(uuid(after));
                filtered.push(&format!(" AND a.id > {after}"));
            }
            let total = match search.offset {
                Some(_) => Some(db.query_row(
                    &format!("SELECT count(*) FROM ({})", filtered.text),
                    rusqlite::params_from_iter(&filtered.params),
                    |row| row.get::<_, i64>(0),
                )?),
                None => None,
            };
            let limit = filtered.bind(search.limit + 1);
            let offset = filtered.bind(search.offset.unwrap_or(0));
            filtered.push(&format!(" ORDER BY a.id LIMIT {limit} OFFSET {offset}"));
            let mut items: Vec<AnnotationHit> = db
                .prepare(&filtered.text)?
                .query_map(rusqlite::params_from_iter(&filtered.params), hit)?
                .collect::<rusqlite::Result<_>>()?;
            let next_cursor = if items.len() > search.limit as usize {
                items.pop();
                items.last().map(|item| item.id)
            } else {
                None
            };
            Ok(AnnotationPage {
                items,
                next_cursor,
                total,
            })
        })
        .await
}

/// The distinct tags matching `pattern`, in code-point order.
pub(super) async fn tags(
    library: &Store,
    pattern: String,
    limit: i64,
    database_id: Option<Uuid>,
) -> Result<Vec<String>, DomainError> {
    library
        .read(move |db| {
            Ok(db
                .prepare(&format!(
                    "SELECT DISTINCT t.value FROM {ANNOTATION_MATCH_JOIN_SQL}
                     JOIN matches m ON m.id = {ANNOTATION_MATCH_UUID_EXPR}, json_each(a.tags) t
                     WHERE t.value LIKE ?1 ESCAPE '\\' AND (?3 IS NULL OR m.database_id = ?3)
                     ORDER BY t.value LIMIT ?2"
                ))?
                .query_map(params![pattern, limit, database_id.map(Id)], |row| {
                    row.get(0)
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}
