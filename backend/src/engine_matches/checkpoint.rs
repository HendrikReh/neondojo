use super::sqlite;

use crate::play::engine_match::{GameCheckpoint, SavedGame};
use anyhow::{Context, Result, ensure};
use uuid::Uuid;

/// One stored game of a unit: its number, the SGF bytes it keeps from the
/// previous game's SGF, its own tail and its encoded state.
pub(super) type StoredGame = (i32, i32, String, Vec<u8>);

/// Rebuilds the latest game of a unit from its stored games, in order.
#[derive(Default)]
pub(super) struct Restore {
    latest: Option<GameCheckpoint>,
    sgf: String,
    evaluations: Vec<(usize, crate::imported_analysis::neongammon::RetainedChecker)>,
    last_game: i32,
}

impl Restore {
    pub(super) fn push(&mut self, (game, prefix, suffix, payload): StoredGame) -> Result<()> {
        let prefix = usize::try_from(prefix)?;
        ensure!(
            game == self.last_game + 1 && self.sgf.is_char_boundary(prefix),
            "Invalid duel game checkpoint sequence"
        );
        self.sgf.truncate(prefix);
        self.sgf.push_str(&suffix);
        let mut state: GameCheckpoint =
            serde_smile::from_slice(&payload).context("Invalid saved duel game state")?;
        ensure!(
            state.progress.completed_games == game,
            "Invalid saved duel game number"
        );
        self.evaluations.append(&mut state.evaluations);
        self.latest = Some(state);
        self.last_game = game;
        Ok(())
    }

    pub(super) fn finish(self) -> Option<SavedGame> {
        let Self {
            latest,
            sgf,
            evaluations,
            ..
        } = self;
        latest.map(|mut state| {
            state.evaluations = evaluations;
            SavedGame { sgf, state }
        })
    }
}


/// [`load`] on `store`.
pub(super) async fn load_in(
    store: &'_ crate::sqlite_store::Store,
    id: Uuid,
    index: i32,
) -> Result<Option<SavedGame>> {
    {
            store
                .read(move |db| sqlite::load_checkpoint(db, id, index))
                .await
        }
}

/// A game's checkpoint as written: its number, prefix, tail and state.
pub(super) struct Checkpoint {
    pub game: i32,
    pub prefix: i32,
    pub suffix: String,
    pub payload: Vec<u8>,
}

pub(super) fn save<'a>(
    store: &'a crate::sqlite_store::Store,
    id: Uuid,
    token: Uuid,
    index: i32,
    previous_sgf: &str,
    sgf: &str,
    state: &GameCheckpoint,
) -> impl Future<Output = Result<()>> + use<'a> {
    let (prefix, suffix) = sgf_delta(previous_sgf, sgf);
    let suffix = suffix.to_owned();
    let payload = serde_smile::to_vec(state);
    let game = state.progress.completed_games;
    async move {
        let checkpoint = Checkpoint {
            game,
            prefix: i32::try_from(prefix)?,
            suffix,
            payload: payload?,
        };
        let saved = {
                sqlite::save_checkpoint(store, id, token, index, checkpoint).await?
            };
        ensure!(saved, "Duel game checkpoint lost its lease");
        Ok(())
    }
}

/// GNUbg normally appends one game to the previous SGF. If it rewrites a
/// previous property, keep the changed tail so the restored SGF is exact.
fn sgf_delta<'a>(previous: &str, current: &'a str) -> (usize, &'a str) {
    let trimmed = previous.trim_end();
    if let Some(suffix) = current.strip_prefix(trimmed) {
        return (trimmed.len(), suffix);
    }
    let mut prefix = previous
        .bytes()
        .zip(current.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !current.is_char_boundary(prefix) {
        prefix -= 1;
    }
    (prefix, &current[prefix..])
}

#[cfg(test)]
mod tests {
    use super::sgf_delta;

    #[test]
    fn sgf_delta_stores_only_the_changed_tail_and_splits_at_a_character_boundary() {
        for (before, after, suffix) in [
            ("(;GM[6])\n", "(;GM[6])\n(;GM[6])\n", "\n(;GM[6])\n"),
            ("(;C[ä])", "(;C[ö])", "ö])"),
            ("", "(;GM[6])", "(;GM[6])"),
        ] {
            let (prefix, delta) = sgf_delta(before, after);
            assert_eq!(delta, suffix);
            assert_eq!(format!("{}{delta}", &before[..prefix]), after);
        }
    }
}
