use crate::{
    api::AppState,
    domain_error::DomainError,
    import::{ConvertedMatch, ImportedMatch, MatchFormat, sgf},
    model::*,
};
use anyhow::{Context, Result};
use axum::body::Bytes;
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub(crate) mod sqlite;

pub(crate) async fn get_match_on(state: &AppState, id: Uuid) -> Result<Option<MatchSummary>> {
    sqlite::get_match(state.library(), id).await
}

/// One owned replay moves from the blocking task to the library writer.
/// For an engine duel the canonical SGF is also the original artifact.
pub(crate) struct PreparedImport {
    filename: String,
    format: MatchFormat,
    original: Option<Bytes>,
    sgf: String,
    imported: ImportedMatch,
    hash: String,
    fingerprint: Option<Vec<u8>>,
    metadata: crate::databases::SourceMetadata,
    source_moves: Vec<sgf::SourceMove>,
    source_analysis: Vec<crate::imported_analysis::ImportedAnalysisData>,
    beaver_enabled: Option<bool>,
    max_cube_value: Option<i32>,
    warnings: Vec<ImportWarning>,
}

impl PreparedImport {
    pub(crate) async fn prepare(
        filename: String,
        format: MatchFormat,
        original: Option<Bytes>,
        ConvertedMatch { sgf, warnings }: ConvertedMatch,
    ) -> Result<Self, DomainError> {
        tokio::task::spawn_blocking(move || {
            let invalid = |e| DomainError::invalid(format!("Invalid game: {e:#}"));
            let trees = sgf::parse_trees(&sgf).map_err(invalid)?;
            let mut source_moves = Vec::new();
            let (imported, games) =
                sgf::replay_importable_trees(&trees, Some(&mut source_moves)).map_err(invalid)?;
            if imported.positions.len() > 100_000 {
                return Err(DomainError::invalid("Expected 1–100000 checker moves"));
            }
            let bytes = original.as_deref().unwrap_or(sgf.as_bytes());
            let hash = format!("{:x}", Sha256::digest(bytes));
            let fingerprint = crate::library::derived::replay_fingerprint(&imported.positions);
            let metadata = crate::databases::metadata_from_trees(&trees);
            let source_analysis =
                crate::imported_analysis::extract_replay(&trees, &games, &source_moves, &imported)?;
            let (beaver_enabled, max_cube_value) = match format {
                MatchFormat::Sgf | MatchFormat::Bgf => {
                    (Some(false), Some(imported.max_cube_value.unwrap_or(32768)))
                }
                _ => format.extract_rollout_rules(bytes).unwrap_or_else(|error| {
                    tracing::warn!(
                        format = format.id(), %error,
                        "Could not extract rollout rules during import"
                    );
                    (None, None)
                }),
            };
            Ok(Self {
                filename,
                format,
                original,
                sgf,
                imported,
                hash,
                fingerprint,
                metadata,
                source_moves,
                source_analysis,
                beaver_enabled,
                max_cube_value,
                warnings,
            })
        })
        .await
        .map_err(anyhow::Error::from)?
    }

    pub(crate) async fn duel(filename: String, sgf: String) -> Result<Self> {
        Self::prepare(filename, MatchFormat::Sgf, None, sgf.into())
            .await
            .context("Invalid engine duel SGF")
    }

    pub(crate) fn sgf(&self) -> &str {
        &self.sgf
    }
}

pub(crate) async fn game_catalog_on(
    state: &AppState,
    match_id: Uuid,
) -> Result<Option<Vec<MatchGame>>> {
    sqlite::game_catalog(state.library(), match_id).await
}

// Computed metadata deliberately stays out of match_games and retained source-less
// collection context. A damaged/unavailable source must not hide the catalog.

async fn apply_game_results(
    mut games: Vec<MatchGame>,
    source: Option<String>,
) -> Result<Vec<MatchGame>> {
    if let Some(source) = source.filter(|source| !source.trim().is_empty()) {
        let parsed = tokio::task::spawn_blocking(move || {
            crate::import::sgf::parse_sgf_with_context(&source)
        })
        .await?;
        if let Ok((imported, _)) = parsed {
            for game in &mut games {
                if let Some(source_game) = imported.games.iter().find(|g| g.game_no == game.game_no)
                    && source_game.white_score == game.white_score
                    && source_game.black_score == game.black_score
                    && source_game.position_count == game.position_count
                {
                    game.result = source_game.result.clone();
                }
            }
        }
    }
    Ok(games)
}

/// The evaluation cube rule of `position` from its game's cube rule and its
/// match's cube cap, `None` for a position without a local match.
pub(crate) fn cube_rule(
    position: &Position,
    row: Option<(Option<bool>, Option<i32>)>,
) -> Result<crate::import::EvaluationCubeRule> {
    use crate::backgammon::ids::{Field, MatchId};
    use crate::import::EvaluationCubeRule;
    let (enabled, cap) = match row {
        None => (position.cube_enabled.unwrap_or(true), None),
        Some((enabled, cap)) => (
            enabled.context("The source game's cube rule is unavailable")?,
            cap,
        ),
    };
    if !enabled {
        return Ok(EvaluationCubeRule::Cubeless);
    }
    if cap.is_none_or(|value| value == 32768) {
        return Ok(EvaluationCubeRule::Standard);
    }
    let id = MatchId::decode(&position.gnubg_match_id).context("Invalid source Match ID")?;
    Ok(EvaluationCubeRule::for_game(
        enabled,
        cap,
        id.get(Field::CRAWFORD) == 1,
        id.get(Field::LENGTH),
        [id.get(Field::SCORE_0), id.get(Field::SCORE_1)],
    ))
}

fn dice_distribution(counts: &[(i32, i32, i64, i64, i64)]) -> DiceStats {
    let total = counts.iter().map(|(_, _, n, _, _)| n).sum();
    let white_total = counts.iter().map(|(_, _, _, w, _)| w).sum();
    let black_total = counts.iter().map(|(_, _, _, _, b)| b).sum();
    let mut rolls = Vec::new();
    for a in 1..=6 {
        for b in a..=6 {
            let (count, white, black) = counts
                .iter()
                .find(|(x, y, _, _, _)| *x == a && *y == b)
                .map(|(_, _, n, w, bl)| (*n, *w, *bl))
                .unwrap_or((0, 0, 0));
            rolls.push(DiceCount {
                dice: [a, b],
                count,
                player_counts: [white, black],
                expected_probability: if a == b { 1.0 / 36.0 } else { 2.0 / 36.0 },
            });
        }
    }
    DiceStats {
        total,
        player_totals: [white_total, black_total],
        rolls,
    }
}
