//! A live session owns one library match. Deletion detaches it until explicitly saved again.
use super::{PlaySession, named_export};
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub const BOT_DATABASE_ID: Uuid = Uuid::from_u128(3);
pub const PAUSED_MATCHES_DATABASE_ID: Uuid = Uuid::from_u128(4);
pub(super) const MATCH_ADVANCED_JOB_ERROR: &str =
    "Match advanced during analysis; analyze the current match again";




fn source(session: &PlaySession, sgf: &str) -> String {
    let shell = format!(
        "(;GM[6]FF[4]CA[UTF-8]PW[Human]PB[GNUbg]MI[length:{}][game:0][ws:0][bs:0])",
        session.match_length
    );
    let mut source = named_export(
        if sgf.is_empty() { &shell } else { sgf },
        &session.human_name,
        session.human_player,
        session.player_name(1 - session.human_player),
    );
    // Distinguish otherwise identical empty/short matches for ordinary copy/import deduplication.
    if let Some(root) = source.find(';') {
        source.insert_str(root + 1, &format!("BTSESSION[{}]", session.id));
    }
    super::forfeit::annotate(session, source)
}

fn setup_turn_patches(
    trees: &[Vec<crate::import::sgf::Node>],
) -> Vec<(usize, usize, &'static str)> {
    let mut patches = Vec::new();
    for (tree_index, nodes) in trees.iter().enumerate() {
        for (index, node) in nodes.iter().enumerate() {
            if !["AE", "AW", "AB"].iter().any(|key| node.contains_key(*key)) {
                continue;
            }
            let player = nodes[index..].iter().find_map(|node| {
                if node.contains_key("W") {
                    Some("W")
                } else if node.contains_key("B") {
                    Some("B")
                } else {
                    None
                }
            });
            if let Some(player) = player
                && node
                    .get("PL")
                    .and_then(|value| value.first())
                    .map(String::as_str)
                    != Some(player)
            {
                patches.push((tree_index, index, player));
            }
        }
    }
    patches
}

fn apply_setup_turn_patches(
    trees: &mut [Vec<crate::import::sgf::Node>],
    patches: Vec<(usize, usize, &'static str)>,
) {
    for (tree_index, node_index, player) in patches {
        trees[tree_index][node_index].insert("PL".into(), vec![player.into()]);
    }
}

// GNUbg 1.05.002 loses SETBOARD's fPlayer on export and writes PL[W]
// even for Black. Archive a strict, interoperable SGF rather than requiring
// every ordinary library consumer to know this native exporter quirk.
pub(super) fn normalize_native_setup_turn(source: String) -> Result<String> {
    let mut trees = crate::import::sgf::parse_trees(&source)?;
    let patches = setup_turn_patches(&trees);
    if patches.is_empty() {
        return Ok(source);
    }
    let (_, native_context) = crate::import::sgf::replay_trees(&trees, true, None)?;
    apply_setup_turn_patches(&mut trees, patches);
    let (_, strict_context) = crate::import::sgf::replay_trees(&trees, false, None)?;
    ensure!(
        native_context == strict_context,
        "Native setup normalization changed a decision context"
    );
    Ok(crate::import::sgf::serialize_trees(&trees))
}

/// Parses `source` once, fixes GNUbg 1.05.002's `SETBOARD` `PL[W]` quirk when
/// present (verifying decision-context equivalence), and returns both the
/// normalized SGF and the replayed match.
pub(super) fn normalize_and_replay_native(
    source: String,
    native_setup_turn: bool,
    source_moves: Option<&mut Vec<crate::import::sgf::SourceMove>>,
) -> Result<(String, crate::import::ImportedMatch)> {
    let mut trees = crate::import::sgf::parse_trees(&source)?;
    let patches = setup_turn_patches(&trees);
    if patches.is_empty() {
        let (imported, _) =
            crate::import::sgf::replay_trees(&trees, native_setup_turn, source_moves)?;
        return Ok((source, imported));
    }
    let (_, native_context) = crate::import::sgf::replay_trees(&trees, true, None)?;
    apply_setup_turn_patches(&mut trees, patches);
    let (imported, strict_context) = crate::import::sgf::replay_trees(&trees, false, source_moves)?;
    ensure!(
        native_context == strict_context,
        "Native setup normalization changed a decision context"
    );
    Ok((crate::import::sgf::serialize_trees(&trees), imported))
}

pub(super) enum ArchiveTarget {
    Existing(Uuid),
    NewIn(Uuid),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SyncMode {
    AppendOnly,
    Rewind,
}

/// Normalized, replayed, and hashed library archive payload computed outside
/// any database transaction.
pub(super) struct PreparedSync {
    pub(super) sgf: String,
    pub(super) imported: crate::import::ImportedMatch,
    pub(super) source_moves: Vec<crate::import::sgf::SourceMove>,
    pub(super) hash: String,
}

impl PreparedSync {
    /// Builds, normalizes, replays, and hashes the archived SGF off the async
    /// runtime before any database transaction is opened.
    pub(super) async fn prepare(session: &PlaySession, sgf: &str) -> Result<Self> {
        // The archived source needs no database state.
        let source = source(session, sgf);
        tokio::task::spawn_blocking(move || {
            let mut source_moves = Vec::new();
            let (sgf, imported) =
                normalize_and_replay_native(source, false, Some(&mut source_moves))?;
            let hash = format!("{:x}", Sha256::digest(sgf.as_bytes()));
            anyhow::Ok(Self {
                sgf,
                imported,
                source_moves,
                hash,
            })
        })
        .await?
    }
}

pub(super) struct SyncOutcome {
    pub(super) match_id: Uuid,
    pub(super) invalidated_jobs: Vec<Uuid>,
}


/// The result state a synced match records.
pub(super) fn result_state(session: &PlaySession) -> &'static str {
    if super::review_gate::finished(session) {
        "completed"
    } else {
        "ongoing"
    }
}

/// The file name of a session's library match.
pub(super) fn filename(session: &PlaySession) -> String {
    if session.is_human_vs_human() {
        format!("Match {}.sgf", session.id)
    } else {
        format!("Bot match {}.sgf", session.id)
    }
}

/// The play mode and human side a new library match records. Bot matches
/// record both so only the human side is catalogued under platform
/// 'neondojo'. Human vs Human matches leave both NULL so both human players
/// are catalogued like imported matches.
pub(super) fn play_side(session: &PlaySession) -> Result<(Option<super::PlayMode>, Option<i16>)> {
    Ok(if session.is_human_vs_human() {
        (None, None)
    } else {
        (
            Some(session.play_mode),
            Some(i16::try_from(session.human_player)?),
        )
    })
}

/// Refuse a source that rewrites a stored decision, or that removes stored
/// decisions in append-only mode or adds decisions in rewind mode.
pub(super) fn check_stored(
    stored: &[crate::model::Position],
    imported: &[crate::import::ImportedPosition],
    mode: SyncMode,
) -> Result<()> {
    match mode {
        SyncMode::AppendOnly => {
            ensure!(
                stored.len() <= imported.len(),
                "Native play source removed existing decisions"
            );
        }
        SyncMode::Rewind => {
            ensure!(
                imported.len() <= stored.len(),
                "Native play rewind added unexpected decisions"
            );
        }
    }
    for (ordinal, (old, new)) in stored.iter().zip(imported).enumerate() {
        ensure!(
            old.ordinal == ordinal as i32
                && old.game_no == new.game_no
                && old.ply == new.ply
                && old.player == new.player
                && old.dice == new.dice
                && old.board == new.board
                && old.position_id == new.position_id
                && old.gnubg_match_id == new.match_id
                && old.notation == new.notation,
            "Native play source rewrote an existing decision"
        );
    }
    Ok(())
}

/// Whether a session's match was played with any assistance.
pub(super) fn assisted(session: &PlaySession) -> bool {
    session.learning_used
        || session.play_mode != super::PlayMode::Competition
        || session
            .pending_decision
            .iter()
            .chain(session.decisions.iter())
            .any(|d| d.assisted || d.revealed || d.warning)
}

#[cfg(test)]
mod tests {
    #[test]
    fn sync_does_not_parse_or_replay_inside_transaction() {
        let source = include_str!("library.rs");
        let sync_start = source
            .find("pub(super) async fn sync(")
            .expect("sync function must exist");
        let sync_end = source[sync_start..]
            .find("pub(super) async fn update_mode_metadata(")
            .expect("update_mode_metadata function must follow sync");
        let sync_body = &source[sync_start..sync_start + sync_end];
        assert!(
            sync_body.contains("prepared: PreparedSync"),
            "library::sync must require PreparedSync computed before opening a transaction"
        );
        assert!(
            !sync_body.contains("normalize_and_replay_native"),
            "library::sync must not call normalize_and_replay_native inside an open transaction"
        );
        assert!(
            !sync_body.contains("spawn_blocking"),
            "library::sync must not run spawn_blocking work inside an open transaction"
        );
    }

}
