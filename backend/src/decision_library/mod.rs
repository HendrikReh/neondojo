//! Storage boundary for the standalone XG decision reviewer.
mod catalog;
mod error_search;
mod metadata;
mod practice;
mod review;
mod sqlite;

use crate::{
    annotations::AnnotationUpdate, imported_analysis::ImportedAnalysisData, model::Position,
    move_catalog::StoredMove,
};
use anyhow::{Result, ensure};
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

pub struct DecisionLibrary(sqlite::Library);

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

#[derive(Debug, Clone)]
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

#[derive(Debug, Clone)]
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
        Ok(Self(sqlite::Library::open(path).await?))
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
        self.0.import(path).await
    }

    pub async fn delete_match(&self, id: Uuid) -> Result<()> {
        self.0.delete_match(id).await
    }

    /// Browse newest imports first. A nonempty query matches a literal substring
    /// in the combined filename and player names. Reuse the cursor with the same query.
    pub async fn matches(&self, query: String, before: Option<i64>) -> Result<MatchPage> {
        let query = checked_query(query)?;
        let mut items = self.0.matches(query, before).await?;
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
        let target = self.0.reopen().await?;
        match target {
            Some(id) => Ok(Some(self.event(id).await?)),
            None => Ok(None),
        }
    }

    pub async fn decision(&self, id: Uuid, ordinal: i32) -> Result<Decision> {
        let event = self.0.checker_event(id, ordinal).await?;
        self.event(event).await
    }

    pub async fn event(&self, id: Uuid) -> Result<Decision> {
        self.0.event(id).await
    }

    pub async fn saved_positions(
        &self,
        query: String,
        before: Option<i64>,
    ) -> Result<SavedPositionPage> {
        let db = &self.0;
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
        let db = &self.0;
        ensure!(
            !decision.target.is_before_roll()
                && matches!(decision.played.kind.as_str(), "checker" | "cube"),
            "Unsupported decision"
        );
        db.set_saved(decision.played.id, saved).await
    }

    pub async fn backup(&self, destination: PathBuf) -> Result<()> {
        self.0.backup(destination).await
    }

    pub async fn restore(
        self: &Arc<Self>,
        source: PathBuf,
    ) -> Result<(Arc<Self>, Option<Decision>)> {
        {
            let (library, decision) = self.0.restore(source).await?;
            Ok((Arc::new(Self(library)), decision))
        }
    }

    pub fn can_switch_previous(&self) -> bool {
        self.0.can_switch_previous()
    }

    pub async fn switch_previous(&self) -> Result<(Arc<Self>, Option<Decision>)> {
        let db = &self.0;
        let (library, decision) = db.switch_previous().await?;
        Ok((Arc::new(Self(library)), decision))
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
        {
            let update = crate::annotations::validate_update(update)
                .map_err(crate::domain_error::DomainError::from)?;
            self.0.save(decision.played.id, update).await
        }
    }
}
