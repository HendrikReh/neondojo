//! Storage boundary for the standalone XG decision reviewer.
mod catalog;
mod sqlite;

use crate::{
    annotations::{AnnotationKind, AnnotationUpdate},
    imported_analysis::ImportedAnalysisData,
    model::Position,
    move_catalog::StoredMove,
    runtime::{CoreConfig, CoreRuntime},
};
use anyhow::{Result, ensure};
use std::path::PathBuf;
use uuid::Uuid;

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
    pub players: [String; 2],
    pub count: i32,
    pub played: StoredMove,
    pub checker: Option<Position>,
    pub neighbors: Neighbors,
    pub analysis: Vec<ImportedAnalysisData>,
    pub comment: String,
    pub version: i64,
    tags: Vec<String>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Neighbors {
    pub previous_checker: Option<Uuid>,
    pub next_checker: Option<Uuid>,
    pub previous_cube: Option<Uuid>,
    pub next_cube: Option<Uuid>,
}

const NEIGHBORS: &str = include_str!("neighbors.sql");

impl DecisionLibrary {
    pub async fn sqlite(path: PathBuf) -> Result<Self> {
        ensure!(
            rusqlite::version_number() >= 3_051_003,
            "Standalone review requires SQLite 3.51.3 or later. Build with --standalone-sqlite (linked SQLite {})",
            sqlite_version()
        );
        Ok(Self::Sqlite(sqlite::Library::open(path).await?))
    }

    pub async fn postgres(url: &str) -> Result<Self> {
        Ok(Self::Postgres(Box::new(
            CoreRuntime::start(CoreConfig::new(url.parse()?)).await?,
        )))
    }

    pub async fn import(&self, path: PathBuf) -> Result<Decision> {
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("xg")),
            "Choose an XG match"
        );
        let id = match self {
            Self::Sqlite(db) => db.import(path).await?,
            Self::Postgres(core) => {
                core.facade()
                    .import_match_path(&path, None)
                    .await?
                    .r#match
                    .id
            }
        };
        self.decision(id, 0).await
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
                    tags: note.tags,
                })
            }
        }
    }

    pub async fn save(&self, decision: &Decision, comment: String) -> Result<i64> {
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
