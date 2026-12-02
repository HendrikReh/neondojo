use rusqlite::{Result, Transaction};
use uuid::Uuid;

const UNSAVED_EVENTS: &str = "SELECT id FROM match_moves WHERE match_uuid=?1
    AND id NOT IN (SELECT move_id FROM saved_positions)";

/// Prune the source in place so retained decisions and their exact event IDs
/// stay attached to their original match context.
pub(super) fn delete_match(tx: &Transaction<'_>, id: Uuid) -> Result<bool> {
    let target = [id.as_bytes()];
    let active = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM matches WHERE id=?1 AND collection_only=0)",
        target,
        |r| r.get::<_, bool>(0),
    )?;
    if !active {
        return Ok(false);
    }

    tx.execute(
        "DELETE FROM review_errors WHERE move_id IN (SELECT id FROM match_moves WHERE match_uuid=?1)",
        target,
    )?;
    tx.execute(
        "DELETE FROM resume WHERE move_id IN (SELECT id FROM match_moves WHERE match_uuid=?1)",
        target,
    )?;
    tx.execute(
        &format!("DELETE FROM cube_notes WHERE move_id IN ({UNSAVED_EVENTS})"),
        target,
    )?;
    tx.execute(
        "DELETE FROM imported_analyses AS a WHERE a.match_uuid=?1 AND NOT EXISTS (
            SELECT 1 FROM match_moves e JOIN saved_positions s ON e.id=s.move_id
            WHERE e.match_uuid=?1 AND e.game_no=a.game_no AND e.move_no=a.source_move_no
        )",
        target,
    )?;
    tx.execute(
        &format!("DELETE FROM match_moves WHERE id IN ({UNSAVED_EVENTS})"),
        target,
    )?;
    tx.execute(
        "DELETE FROM decisions WHERE match_id=?1 AND NOT EXISTS (
            SELECT 1 FROM match_moves WHERE position_uuid=decisions.id
        )",
        target,
    )?;
    let retained = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM match_moves WHERE match_uuid=?1)",
        target,
        |r| r.get::<_, bool>(0),
    )?;
    if retained {
        // Imports use 32-byte SHA-256 digests. The 16-byte match UUID
        // reserves a distinct deduplication key for each retained host.
        // Keep decision_count aligned with retained checker decisions while
        // respecting the schema's CHECK(decision_count > 0) when only cube
        // decisions are retained.
        tx.execute(
            "UPDATE matches
             SET collection_only=1,
                 hash=id,
                 original=x'',
                 sgf='',
                 games='[]',
                 decision_count=coalesce(
                     nullif((SELECT count(*) FROM decisions WHERE match_id=?1), 0),
                     (SELECT count(*) FROM match_moves WHERE match_uuid=?1)
                 )
             WHERE id=?1",
            target,
        )?;
    } else {
        tx.execute("DELETE FROM match_details WHERE match_id=?1", target)?;
        tx.execute("DELETE FROM match_search WHERE match_id=?1", target)?;
        tx.execute("DELETE FROM matches WHERE id=?1", target)?;
    }
    Ok(true)
}
