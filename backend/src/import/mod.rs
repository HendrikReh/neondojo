//! Strict standard-backgammon imports, replayed with the rules and boards of
//! [`crate::backgammon`]. The same module owns the XG writer, so both
//! directions share one reading of the binary format.

mod bgf;
mod format;
pub mod mat;
pub(crate) mod match_context;
pub(crate) mod ogxm;
pub(crate) mod sgf;
mod xg;
mod xg_export;
pub use bgf::bgf_to_sgf;
pub use format::ConvertedMatch;
pub(crate) use format::{BeaverRule, MatchFormat, supported_extensions};
pub use ogxm::ogxm_to_sgf;
pub use sgf::parse_sgf;
#[cfg(test)]
pub(crate) use xg::xg_to_sgf;
pub(crate) use xg::{XgMatchRating, read_rating as read_xg_rating};
pub use xg::{XgRolloutDetail, convert_xg};
pub(crate) use xg::{decode_xg_rollout, rollout_rules as xg_rollout_rules, xg_rollout_stream};
pub use xg_export::{XgExportMetadata, sgf_to_xg};

#[derive(Debug, Clone)]
pub struct ImportedMatch {
    pub players: [String; 2],
    pub match_length: i32,
    pub(crate) max_cube_value: Option<i32>,
    pub positions: Vec<ImportedPosition>,
    pub games: Vec<crate::model::MatchGame>,
}

fn validate_cube_limit(cap: i32) -> anyhow::Result<i32> {
    anyhow::ensure!(
        (1..=32768).contains(&cap) && (cap as u32).is_power_of_two(),
        "The cube limit must be a power of two between 1 and 32768"
    );
    Ok(cap)
}

/// The cube rule an evaluator must support at the game's starting score.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EvaluationCubeRule {
    Standard,
    Cubeless,
    Capped(i32),
}

impl EvaluationCubeRule {
    pub(crate) fn for_game(
        enabled: bool,
        cap: Option<i32>,
        crawford: bool,
        length: i32,
        scores: [i32; 2],
    ) -> Self {
        if !enabled {
            return Self::Cubeless;
        }
        // When the cap covers both players’ points to go, further doubles cannot affect equity.
        if let Some(cap) = cap
            && cap < 32768
            && !crawford
            && (length == 0 || length - scores[0].min(scores[1]) > cap)
        {
            return Self::Capped(cap);
        }
        Self::Standard
    }

    pub(crate) fn native_cube_enabled(self) -> anyhow::Result<bool> {
        match self {
            Self::Standard => Ok(true),
            Self::Cubeless => Ok(false),
            Self::Capped(cap) => {
                anyhow::bail!("This evaluation does not support a doubling cube capped at {cap}")
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct ImportedPosition {
    pub cube_enabled: bool,
    pub game_no: i32,
    pub ply: i32,
    pub player: i32,
    pub dice: [i32; 2],
    pub board: Vec<i32>,
    pub position_id: String,
    pub match_id: String,
    pub notation: String,
}

#[cfg(test)]
mod tests;
