//! Storage boundary for the standalone XG decision reviewer.
mod catalog;
mod sqlite;

use crate::{
    annotations::{AnnotationKind, AnnotationUpdate},
    imported_analysis::ImportedAnalysisData,
    model::Position,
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
    pub position: Position,
    pub source_move_no: i32,
    pub analysis: Vec<ImportedAnalysisData>,
    pub comment: String,
    pub version: i64,
    tags: Vec<String>,
}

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

    /// Reopen the most recently saved position note, or the first decision of the latest XG.
    pub async fn reopen(&self) -> Result<Option<Decision>> {
        let target = match self {
            Self::Sqlite(db) => db.reopen().await?,
            Self::Postgres(core) => {
                let pool = &core.state().pool;
                let annotated = sqlx::query_as::<_, (Uuid, i32)>(
                    "SELECT p.match_uuid,p.ordinal FROM annotations a
                     JOIN positions p ON p.id=a.position_uuid JOIN matches m ON m.id=p.match_uuid
                     WHERE m.database_id=(SELECT id FROM databases WHERE is_default) AND m.format='xg' ORDER BY a.updated_at DESC,a.id LIMIT 1",
                )
                .fetch_optional(pool)
                .await?;
                match annotated {
                    Some(target) => Some(target),
                    None => sqlx::query_scalar(
                        "SELECT id FROM matches WHERE database_id=(SELECT id FROM databases WHERE is_default)
                         AND format='xg' AND position_count>0 ORDER BY created_at DESC,id LIMIT 1"
                    ).fetch_optional(pool).await?.map(|id| (id, 0)),
                }
            }
        };
        match target {
            Some((id, ordinal)) => Ok(Some(self.decision(id, ordinal).await?)),
            None => Ok(None),
        }
    }

    pub async fn decision(&self, id: Uuid, ordinal: i32) -> Result<Decision> {
        match self {
            Self::Sqlite(db) => db.decision(id, ordinal).await,
            Self::Postgres(core) => {
                let facade = core.facade();
                let summary = facade.get_match(id).await?;
                let (target,source_move_no) = sqlx::query_as::<_,(Uuid,i32)>(
                    "SELECT p.id,m.move_no FROM positions p JOIN match_moves m ON m.position_uuid=p.id WHERE p.match_uuid=$1 AND p.ordinal=$2",
                )
                .bind(id)
                .bind(ordinal)
                .fetch_one(&core.state().pool)
                .await?;
                let position = facade.get_position(target).await?;
                let note = facade
                    .get_annotations(AnnotationKind::Position, target)
                    .await?;
                Ok(Decision {
                    filename: summary.filename,
                    players: [summary.white, summary.black],
                    count: summary.position_count,
                    position,
                    source_move_no,
                    analysis: facade
                        .get_position_imported_analysis(target)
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
                db.save(decision.position.id, update).await
            }
            Self::Postgres(core) => Ok(core
                .facade()
                .save_annotations(AnnotationKind::Position, decision.position.id, update)
                .await?
                .version),
        }
    }
}
