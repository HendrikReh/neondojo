use crate::{api::AppState, import::ImportedMatch, model::*};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub(crate) mod sqlite;

// Keep large source artifacts out of every summary/list response at the SQL boundary.

#[allow(clippy::too_many_arguments)]
pub(crate) async fn import_source(
    state: &AppState,
    filename: &str,
    format: &str,
    bytes: &[u8],
    sgf: &str,
    imported: &ImportedMatch,
    warnings: Vec<ImportWarning>,
    database_id: Uuid,
) -> Result<ImportResponse> {
    let prepared = MatchImport::prepare(filename, format, bytes, sgf, imported)
        .await?
        .with_warnings(warnings);
    sqlite::insert_match_import(state.library(), database_id, prepared).await
}

pub(crate) async fn get_match_on(state: &AppState, id: Uuid) -> Result<Option<MatchSummary>> {
    sqlite::get_match(state.library(), id).await
}

pub(crate) struct MatchImport<'a> {
    filename: &'a str,
    format: &'a str,
    bytes: &'a [u8],
    sgf: &'a str,
    imported: &'a ImportedMatch,
    hash: String,
    metadata: crate::databases::SourceMetadata,
    source_moves: Vec<crate::import::sgf::SourceMove>,
    source_analysis: Vec<crate::imported_analysis::ImportedAnalysisData>,
    beaver_enabled: Option<bool>,
    max_cube_value: Option<i32>,
    warnings: Vec<ImportWarning>,
}

impl<'a> MatchImport<'a> {
    pub(crate) async fn prepare(
        filename: &'a str,
        format: &'a str,
        bytes: &'a [u8],
        sgf: &'a str,
        imported: &'a ImportedMatch,
    ) -> Result<Self> {
        ensure!(
            !imported.positions.is_empty(),
            "The file contains no checker moves"
        );
        ensure!(
            imported.positions.len() <= 100_000,
            "Too many positions in one file"
        );
        let analysis_source = sgf.to_owned();
        let declared_cap = imported.max_cube_value.unwrap_or(32768);
        let parsed_format = crate::import::MatchFormat::from_extension(format);
        let original = bytes.to_vec();
        // Hashing and parsing a large source would stall the async runtime.
        let (hash, metadata, source_moves, source_analysis, (beaver_enabled, max_cube_value)) =
            tokio::task::spawn_blocking(move || {
                let hash = format!("{:x}", Sha256::digest(&original));
                let metadata = crate::databases::source_metadata(&analysis_source);
                let (moves, analysis) =
                    crate::imported_analysis::extract_with_moves(&analysis_source)?;
                let rules = match parsed_format {
                    Some(crate::import::MatchFormat::Sgf | crate::import::MatchFormat::Bgf) => (Some(false), Some(declared_cap)),
                    Some(fmt) => match fmt.extract_rollout_rules(&original) {
                        Ok(rules) => rules,
                        Err(error) => {
                            tracing::warn!(format = fmt.id(), %error, "Could not extract rollout rules during import");
                            (None, None)
                        }
                    },
                    None => (None, None),
                };
                anyhow::Ok((hash, metadata, moves, analysis, rules))
            })
            .await??;
        Ok(Self {
            filename,
            format,
            bytes,
            sgf,
            imported,
            hash,
            metadata,
            source_moves,
            source_analysis,
            beaver_enabled,
            max_cube_value,
            warnings: Vec::new(),
        })
    }

    pub(crate) fn with_warnings(mut self, warnings: Vec<ImportWarning>) -> Self {
        self.warnings = warnings;
        self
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
