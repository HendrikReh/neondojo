//! Storage boundary for the standalone XG decision reviewer.
mod catalog;
mod error_search;
mod metadata;
mod practice;
mod review;
mod sqlite;

use crate::{
    annotations::{AnnotationKind, AnnotationUpdate},
    domain_error::DomainError,
    imported_analysis::ImportedAnalysisData,
    model::Position,
    move_catalog::StoredMove,
    runtime::{CoreConfig, CoreRuntime},
};
use anyhow::{Context, Result, ensure};
use std::{path::PathBuf, sync::Arc};
use uuid::Uuid;

pub use error_search::{ErrorSearchCursor, ErrorSearchHit, ErrorSearchPage};
pub use metadata::MatchDetails;
pub use practice::{ImportedPracticeQuestion, PracticeHistoryDay};
pub use review::{ReviewCursor, ReviewFilter, ReviewKind, ReviewPage, ReviewRow, ReviewTarget};
pub(crate) use sqlite::selected_library_path;

pub fn sqlite_version() -> &'static str {
    rusqlite::version()
}

pub enum DecisionLibrary {
    Sqlite(sqlite::Library),
    Postgres(Box<CoreRuntime>),
}

#[derive(Clone, Debug)]
pub struct Decision {
    pub filename: String,
    pub target: ReviewTarget,
    pub source_available: bool,
    pub players: [String; 2],
    pub count: i32,
    pub played: StoredMove,
    pub checker: Option<Position>,
    pub neighbors: Neighbors,
    pub analysis: Vec<ImportedAnalysisData>,
    pub comment: String,
    pub version: i64,
    pub saved: bool,
    tags: Vec<String>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct LibraryMatch {
    pub id: Uuid,
    pub filename: String,
    pub display_name: String,
    pub white: String,
    pub black: String,
    pub position_count: i32,
    pub(super) sequence: i64,
}

#[derive(Debug)]
pub struct MatchPage {
    pub items: Vec<LibraryMatch>,
    pub next: Option<i64>,
}

#[derive(Debug)]
pub struct SavedPosition {
    pub event_id: Uuid,
    pub filename: String,
    pub players: [String; 2],
    pub game_no: i32,
    pub source_event: i32,
    pub checker_ply: Option<i32>,
    pub notation: String,
    sequence: i64,
}

#[derive(Debug)]
pub struct SavedPositionPage {
    pub items: Vec<SavedPosition>,
    pub next: Option<i64>,
}

const PAGE_SIZE: usize = 25;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Neighbors {
    pub previous_checker: Option<Uuid>,
    pub next_checker: Option<Uuid>,
    pub previous_cube: Option<Uuid>,
    pub next_cube: Option<Uuid>,
}

const NEIGHBORS: &str = include_str!("neighbors.sql");

fn checked_query(query: String) -> Result<String> {
    let query = query.trim().to_owned();
    ensure!(
        query.is_empty() || ((3..=200).contains(&query.chars().count()) && !query.contains('\0')),
        "Search needs 3–200 characters"
    );
    Ok(query)
}

impl DecisionLibrary {
    pub async fn sqlite(path: PathBuf) -> Result<Self> {
        ensure!(
            rusqlite::version_number() >= 3_051_003,
            "Standalone review requires SQLite 3.51.3 or later. Build with --standalone-sqlite (linked SQLite {})",
            sqlite_version()
        );
        Self::sqlite_unchecked(path).await
    }

    /// Opens an on-disk SQLite library without requiring the packaged 3.51.3+
    /// standalone SQLite build (used by in-repo GPUI tests against Cargo's
    /// linked SQLite).
    #[doc(hidden)]
    pub async fn sqlite_unchecked(path: PathBuf) -> Result<Self> {
        Ok(Self::Sqlite(sqlite::Library::open(path).await?))
    }

    pub async fn postgres(url: &str) -> Result<Self> {
        Ok(Self::Postgres(Box::new(
            CoreRuntime::start(CoreConfig::new(url.parse()?)).await?,
        )))
    }

    pub async fn import(&self, path: PathBuf) -> Result<Decision> {
        let (id, _) = self.import_file(path).await?;
        self.decision(id, 0).await
    }

    /// The boolean indicates an existing match with the same source.
    pub async fn import_file(&self, path: PathBuf) -> Result<(Uuid, bool)> {
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("xg")),
            "Choose an XG match"
        );
        match self {
            Self::Sqlite(db) => db.import(path).await,
            Self::Postgres(core) => {
                let imported = core.facade().import_match_path(&path, None).await?;
                Ok((imported.r#match.id, imported.duplicate))
            }
        }
    }

    pub async fn delete_match(&self, id: Uuid) -> Result<()> {
        match self {
            Self::Sqlite(db) => db.delete_match(id).await,
            Self::Postgres(core) => {
                let result = core.facade().delete_matches(vec![id], None).await?;
                let item = result
                    .results
                    .into_iter()
                    .next()
                    .context("No match deletion result")?;
                match item.status.as_str() {
                    "deleted" => Ok(()),
                    "not_found" => Err(DomainError::missing().into()),
                    "busy" => Err(DomainError::conflict("Match has active work").into()),
                    _ => anyhow::bail!("{}", item.error.as_deref().unwrap_or(&item.status)),
                }
            }
        }
    }

    /// Browse newest imports first. A nonempty query matches a literal substring
    /// in the combined filename and player names. Reuse the cursor with the same query.
    pub async fn matches(&self, query: String, before: Option<i64>) -> Result<MatchPage> {
        let query = checked_query(query)?;
        let mut items = match self {
            Self::Sqlite(db) => db.matches(query, before).await?,
            Self::Postgres(core) => sqlx::query_as::<_, LibraryMatch>(
                "SELECT id, filename, coalesce(nullif(display_name,''),filename) AS display_name,
                            white, black, position_count, match_no AS sequence
                 FROM matches
                 WHERE database_id=(SELECT id FROM databases WHERE is_default)
                   AND format='xg' AND NOT collection_only AND position_count>0
                   AND ($1::bigint IS NULL OR match_no<$1)
                   AND ($2::text IS NULL OR search_text LIKE $2)
                 ORDER BY match_no DESC LIMIT $3",
            )
            .bind(before)
            .bind((!query.is_empty()).then(|| crate::search::literal_pattern(&query)))
            .bind((PAGE_SIZE + 1) as i64)
            .fetch_all(&core.state().pool)
            .await?,
        };
        let next = if items.len() > PAGE_SIZE {
            items.pop();
            items.last().map(|row| row.sequence)
        } else {
            None
        };
        Ok(MatchPage { items, next })
    }

    /// Reopen the last annotated occurrence, or the first checker of the newest XG.
    pub async fn reopen(&self) -> Result<Option<Decision>> {
        let target = match self {
            Self::Sqlite(db) => db.reopen().await?,
            Self::Postgres(core) => {
                let pool = &core.state().pool;
                let annotated = sqlx::query_scalar(
                    "SELECT e.id FROM annotations a JOIN match_moves e
                     ON e.position_uuid=a.position_uuid OR (e.id=a.move_uuid AND e.kind='cube')
                     JOIN matches m ON m.id=e.match_uuid WHERE m.database_id=(SELECT id FROM databases WHERE is_default)
                     AND m.format='xg' ORDER BY a.updated_at DESC,a.id LIMIT 1",
                ).fetch_optional(pool).await?;
                match annotated {
                    Some(id) => Some(id),
                    None => sqlx::query_scalar(
                        "SELECT e.id FROM matches m JOIN positions p ON p.match_uuid=m.id AND p.ordinal=0
                         JOIN match_moves e ON e.position_uuid=p.id WHERE m.database_id=(SELECT id FROM databases WHERE is_default)
                         AND m.format='xg' ORDER BY m.created_at DESC,m.id LIMIT 1"
                    ).fetch_optional(pool).await?,
                }
            }
        };
        match target {
            Some(id) => Ok(Some(self.event(id).await?)),
            None => Ok(None),
        }
    }

    pub async fn decision(&self, id: Uuid, ordinal: i32) -> Result<Decision> {
        let event = match self {
            Self::Sqlite(db) => db.checker_event(id, ordinal).await?,
            Self::Postgres(core) => sqlx::query_scalar(
                "SELECT m.id FROM positions p JOIN match_moves m ON m.position_uuid=p.id WHERE p.match_uuid=$1 AND p.ordinal=$2"
            ).bind(id).bind(ordinal).fetch_one(&core.state().pool).await?,
        };
        self.event(event).await
    }

    pub async fn event(&self, id: Uuid) -> Result<Decision> {
        match self {
            Self::Sqlite(db) => db.event(id).await,
            Self::Postgres(core) => {
                let facade = core.facade();
                let played = facade.get_move(id).await?;
                ensure!(
                    matches!(played.kind.as_str(), "checker" | "cube"),
                    "Unsupported decision"
                );
                let summary = facade.get_match(played.match_uuid).await?;
                let checker = match played.position_uuid {
                    Some(p) => Some(facade.get_position(p).await?),
                    None => None,
                };
                let note = facade.get_annotations(AnnotationKind::Move, id).await?;
                let neighbors = sqlx::query_as(NEIGHBORS)
                    .bind(played.match_uuid)
                    .bind(played.game_no)
                    .bind(played.move_no)
                    .fetch_one(&core.state().pool)
                    .await?;
                Ok(Decision {
                    filename: summary.filename,
                    target: ReviewTarget::Played(id),
                    source_available: summary.source_available,
                    players: [summary.white, summary.black],
                    count: summary.position_count,
                    played,
                    checker,
                    neighbors,
                    analysis: facade
                        .get_move_imported_analysis(id)
                        .await?
                        .into_iter()
                        .map(|r| r.data)
                        .collect(),
                    comment: note.comment,
                    version: note.version,
                    saved: false,
                    tags: note.tags,
                })
            }
        }
    }

    pub async fn saved_positions(
        &self,
        query: String,
        before: Option<i64>,
    ) -> Result<SavedPositionPage> {
        let Self::Sqlite(db) = self else {
            anyhow::bail!("Saved Positions in the reviewer requires standalone SQLite");
        };
        let mut items = db.saved_positions(checked_query(query)?, before).await?;
        let next = if items.len() > PAGE_SIZE {
            items.pop();
            items.last().map(|row| row.sequence)
        } else {
            None
        };
        Ok(SavedPositionPage { items, next })
    }

    pub async fn set_saved(&self, decision: &Decision, saved: bool) -> Result<()> {
        let Self::Sqlite(db) = self else {
            anyhow::bail!("Saved Positions in the reviewer requires standalone SQLite");
        };
        ensure!(
            !decision.target.is_before_roll()
                && matches!(decision.played.kind.as_str(), "checker" | "cube"),
            "Unsupported decision"
        );
        db.set_saved(decision.played.id, saved).await
    }

    pub async fn backup(&self, destination: PathBuf) -> Result<()> {
        match self {
            Self::Sqlite(db) => db.backup(destination).await,
            Self::Postgres(core) => {
                core.facade().export_backup_to_path(&destination).await?;
                Ok(())
            }
        }
    }

    pub async fn restore(
        self: &Arc<Self>,
        source: PathBuf,
    ) -> Result<(Arc<Self>, Option<Decision>)> {
        match self.as_ref() {
            Self::Sqlite(db) => {
                let (library, decision) = db.restore(source).await?;
                Ok((Arc::new(Self::Sqlite(library)), decision))
            }
            Self::Postgres(core) => {
                core.facade().restore_backup_path(&source, true).await?;
                Ok((self.clone(), self.reopen().await?))
            }
        }
    }

    pub fn can_switch_previous(&self) -> bool {
        matches!(self, Self::Sqlite(db) if db.can_switch_previous())
    }

    pub async fn switch_previous(&self) -> Result<(Arc<Self>, Option<Decision>)> {
        let Self::Sqlite(db) = self else {
            anyhow::bail!("Previous library switching is available for standalone SQLite");
        };
        let (library, decision) = db.switch_previous().await?;
        Ok((Arc::new(Self::Sqlite(library)), decision))
    }

    pub async fn save(&self, decision: &Decision, comment: String) -> Result<i64> {
        ensure!(
            !decision.target.is_before_roll(),
            "Pre-roll cube previews are read-only"
        );
        let update = AnnotationUpdate {
            tags: decision.tags.clone(),
            expected_version: decision.version,
            comment,
        };
        match self {
            Self::Sqlite(db) => {
                let update = crate::annotations::validate_update(update)
                    .map_err(crate::domain_error::DomainError::from)?;
                db.save(decision.played.id, update).await
            }
            Self::Postgres(core) => Ok(core
                .facade()
                .save_annotations(AnnotationKind::Move, decision.played.id, update)
                .await?
                .version),
        }
    }
}
