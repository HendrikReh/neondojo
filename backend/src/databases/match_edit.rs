//! Selective, transactional Library edits to one or more matches.

use super::{DatabaseMatch, MAX_ACTIONS, METADATA_RESULT_STATES, MatchDate, library_matches};
use crate::{
    annotations::{AnnotationKind, AnnotationUpdate, sqlite as notes, validate_update},
    domain_error::DomainError,
    library::derived,
    play::finished_session_sqlite,
    sqlite_store::{Store, WriteTx, codec::Id},
};
use rusqlite::{OptionalExtension, named_params, params};
use std::collections::{BTreeSet, HashSet};
use uuid::Uuid;

#[derive(Clone, Copy, Debug)]
pub struct MatchEditTarget {
    pub id: Uuid,
    pub version: i64,
    pub annotation_version: i64,
}

impl From<&DatabaseMatch> for MatchEditTarget {
    fn from(row: &DatabaseMatch) -> Self {
        Self {
            id: row.id,
            version: row.version,
            annotation_version: row.annotation_version,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MatchTagEdit {
    Replace(Vec<String>),
    Modify {
        add: Vec<String>,
        remove: Vec<String>,
    },
}

/// An omitted field is preserved. For nullable fields, Some(None) clears it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatchEdit {
    pub review_state: Option<super::ReviewState>,
    pub display_name: Option<String>,
    pub white: Option<String>,
    pub black: Option<String>,
    pub played_on: Option<Option<MatchDate>>,
    pub tournament: Option<Option<String>>,
    pub round: Option<Option<String>>,
    pub place: Option<Option<String>>,
    pub result_state: Option<String>,
    pub white_score: Option<Option<i32>>,
    pub black_score: Option<Option<i32>>,
    pub white_pr: Option<Option<f64>>,
    pub black_pr: Option<Option<f64>>,
    pub comment: Option<String>,
    pub tags: Option<MatchTagEdit>,
}

fn validate_edit_count(count: usize) -> Result<(), DomainError> {
    if !(1..=MAX_ACTIONS).contains(&count) {
        return Err(DomainError::invalid("Select between 1 and 100 matches"));
    }
    Ok(())
}

pub(crate) async fn load(
    library: &Store,
    ids: Vec<Uuid>,
) -> Result<Vec<DatabaseMatch>, DomainError> {
    validate_edit_count(ids.len())?;
    library
        .read(move |db| {
            let rows = library_matches(db, &ids)?;
            if rows.len() != ids.len() || rows.iter().any(|row| !row.source_available) {
                return Err(DomainError::missing());
            }
            Ok(rows)
        })
        .await
}

pub(crate) async fn save(
    library: &Store,
    targets: Vec<MatchEditTarget>,
    edit: MatchEdit,
) -> Result<Vec<Uuid>, DomainError> {
    validate_edit_count(targets.len())?;
    let ids: HashSet<_> = targets.iter().map(|target| target.id).collect();
    if ids.len() != targets.len() {
        return Err(DomainError::invalid("Select each match only once"));
    }
    let edit = validate(edit)?;
    if edit == MatchEdit::default() {
        return Ok(Vec::new());
    }
    library
        .write(move |tx| {
            for target in &targets {
                save_one(tx, *target, &edit)?;
            }
            Ok(targets.into_iter().map(|target| target.id).collect())
        })
        .await
}

fn validate(mut edit: MatchEdit) -> Result<MatchEdit, DomainError> {
    let optional = |value: &mut Option<Option<String>>, max| -> Result<(), DomainError> {
        if let Some(value) = value.as_mut() {
            *value = value
                .take()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            validate_text(value.as_deref(), max)?;
        }
        Ok(())
    };
    for value in [&mut edit.display_name, &mut edit.white, &mut edit.black] {
        if let Some(text) = value {
            *text = text.trim().to_owned();
        }
        validate_text(value.as_deref(), 240)?;
    }
    optional(&mut edit.tournament, 240)?;
    optional(&mut edit.round, 120)?;
    optional(&mut edit.place, 240)?;
    if edit
        .result_state
        .as_deref()
        .is_some_and(|s| !METADATA_RESULT_STATES.contains(&s))
        || [edit.white_score, edit.black_score]
            .into_iter()
            .flatten()
            .flatten()
            .any(|v| v < 0)
    {
        return Err(DomainError::invalid("Invalid match result or score"));
    }
    if [edit.white_pr, edit.black_pr]
        .into_iter()
        .flatten()
        .flatten()
        .any(|v| !v.is_finite() || v < 0.0)
    {
        return Err(DomainError::invalid(
            "Performance ratings must be finite nonnegative numbers",
        ));
    }
    Ok(edit)
}

fn validate_text(value: Option<&str>, max: usize) -> Result<(), DomainError> {
    if value.is_some_and(|s| s.chars().count() > max || s.chars().any(char::is_control)) {
        return Err(DomainError::invalid("Invalid match metadata"));
    }
    Ok(())
}

/// Whether a stored match can show PR, for a match row named m and session ps.
macro_rules! can_display_pr_sql {
    () => {
        concat!(
            "(NOT m.collection_only AND NOT m.play_assisted ",
            "AND (m.play_mode IS NULL OR (m.play_mode = 'competition' AND (ps.id IS NULL OR ",
            $crate::play::finished_session_sqlite!("ps"),
            "))))"
        )
    };
}
pub(super) use can_display_pr_sql;

fn save_one(
    tx: &WriteTx<'_>,
    target: MatchEditTarget,
    edit: &MatchEdit,
) -> Result<(), DomainError> {
    let id = Id(target.id);
    let Some((version, white, black, played_on, live, can_display_pr)) = tx
        .query_row(
            concat!(
                "SELECT m.metadata_version, m.white, m.black, m.played_on, ",
                "ps.id IS NOT NULL AND (ps.paused_from_database_id IS NOT NULL OR NOT ",
                finished_session_sqlite!("ps"),
                "), ",
                can_display_pr_sql!(),
                " FROM matches m LEFT JOIN play_sessions ps ON ps.library_match_id = m.id",
                " WHERE m.id = ?1 AND NOT m.collection_only"
            ),
            [id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, bool>(4)?,
                    row.get::<_, bool>(5)?,
                ))
            },
        )
        .optional()?
    else {
        return Err(DomainError::missing());
    };
    if target.version != version {
        return Err(DomainError::conflict(
            "Metadata changed; reopen the editor before saving",
        ));
    }
    if live
        && (edit.white.is_some()
            || edit.black.is_some()
            || edit.result_state.is_some()
            || edit.white_score.is_some()
            || edit.black_score.is_some())
    {
        return Err(DomainError::invalid(
            "Finish the match before editing its players or result",
        ));
    }
    if (edit.white_pr.is_some() || edit.black_pr.is_some()) && !can_display_pr {
        return Err(DomainError::invalid(
            "Performance ratings are unavailable for this match",
        ));
    }

    let new_date = edit.played_on.flatten().map(|date| date.to_string());
    tx.execute(
        "UPDATE matches SET
             display_name = coalesce(:name, display_name),
             white = coalesce(:white, white),
             black = coalesce(:black, black),
             played_on = iif(:set_played, :played, played_on),
             tournament = iif(:set_event, :event, tournament),
             round = iif(:set_round, :round, round),
             place = iif(:set_place, :place, place),
             result_state = coalesce(:result, result_state),
             white_score = iif(:set_white_score, :white_score, white_score),
             black_score = iif(:set_black_score, :black_score, black_score),
             metadata_version = metadata_version + 1
         WHERE id = :id",
        named_params! {
            ":id": id, ":name": edit.display_name,
            ":white": edit.white, ":black": edit.black,
            ":set_played": edit.played_on.is_some(), ":played": new_date,
            ":set_event": edit.tournament.is_some(), ":event": edit.tournament.as_ref().and_then(Option::as_ref),
            ":set_round": edit.round.is_some(), ":round": edit.round.as_ref().and_then(Option::as_ref),
            ":set_place": edit.place.is_some(), ":place": edit.place.as_ref().and_then(Option::as_ref),
            ":result": edit.result_state,
            ":set_white_score": edit.white_score.is_some(), ":white_score": edit.white_score.flatten(),
            ":set_black_score": edit.black_score.is_some(), ":black_score": edit.black_score.flatten(),
        },
    )?;
    if let Some(state) = edit.review_state {
        if state == super::ReviewState::New {
            tx.execute("DELETE FROM match_review_states WHERE match_id=?1", [id])?;
        } else {
            tx.execute(
                "INSERT INTO match_review_states(match_id,state) VALUES(?1,?2)
                ON CONFLICT(match_id) DO UPDATE SET state=excluded.state",
                params![id, state.key()],
            )?;
        }
    }
    let renamed = edit.white.as_ref().is_some_and(|new| *new != white)
        || edit.black.as_ref().is_some_and(|new| *new != black);
    if renamed {
        derived::catalog_match_players(tx, target.id)?;
    }
    if renamed || (edit.played_on.is_some() && new_date != played_on) {
        derived::forget_decision_index_match(tx, target.id)?;
    }
    if edit.white_pr.is_some() || edit.black_pr.is_some() {
        tx.execute(
            "INSERT INTO match_pr_overrides (match_id, white_pr, black_pr) VALUES (?1, ?2, ?3)
             ON CONFLICT (match_id) DO UPDATE SET
                 white_pr = iif(?4, excluded.white_pr, white_pr),
                 black_pr = iif(?5, excluded.black_pr, black_pr)",
            params![
                id,
                edit.white_pr.flatten(),
                edit.black_pr.flatten(),
                edit.white_pr.is_some(),
                edit.black_pr.is_some()
            ],
        )?;
        tx.execute(
            "DELETE FROM match_pr_overrides WHERE match_id = ?1 AND white_pr IS NULL AND black_pr IS NULL",
            [id],
        )?;
    }
    if edit.comment.is_some() || edit.tags.is_some() {
        save_note(tx, target, edit)?;
    }
    Ok(())
}

fn save_note(
    tx: &WriteTx<'_>,
    target: MatchEditTarget,
    edit: &MatchEdit,
) -> Result<(), DomainError> {
    let mut current = notes::note(tx, AnnotationKind::Match, target.id)?;
    if current.version != target.annotation_version {
        return Err(DomainError::conflict(
            "Match notes changed; reopen the editor before saving",
        ));
    }
    match &edit.tags {
        Some(MatchTagEdit::Replace(tags)) => current.tags.clone_from(tags),
        Some(MatchTagEdit::Modify { add, remove }) => {
            let removed: BTreeSet<_> = remove
                .iter()
                .map(|tag| super::normalize_tag(tag))
                .collect::<Result<_, _>>()?;
            current.tags.retain(|tag| !removed.contains(tag));
            current.tags.extend(add.iter().cloned());
        }
        None => {}
    }
    let note = validate_update(AnnotationUpdate {
        tags: current.tags,
        comment: edit.comment.clone().unwrap_or(current.comment),
        expected_version: current.version,
    })?;
    notes::save_on(tx, AnnotationKind::Match, target.id, note)?;
    Ok(())
}
