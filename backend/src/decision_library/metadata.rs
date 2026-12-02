use super::DecisionLibrary;
use crate::{
    databases::{DatabaseMatch, MetadataWrite},
    domain_error::DomainError,
};
use anyhow::Result;
use chrono::{Datelike, NaiveDate};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchDetails {
    pub display_name: String,
    pub played_on: Option<NaiveDate>,
    pub tournament: Option<String>,
    pub version: i64,
}

impl From<DatabaseMatch> for MatchDetails {
    fn from(row: DatabaseMatch) -> Self {
        Self {
            display_name: row.display_name,
            played_on: row.played_on,
            tournament: row.tournament,
            version: row.version,
        }
    }
}

impl DecisionLibrary {
    pub async fn match_details(&self, id: Uuid) -> Result<MatchDetails> {
        match self {
            Self::Sqlite(db) => db.match_details(id).await,
            Self::Postgres(core) => Ok(core.facade().get_match_metadata(id).await?.into()),
        }
    }

    pub async fn update_match_details(
        &self,
        id: Uuid,
        mut edit: MatchDetails,
    ) -> Result<MatchDetails> {
        edit.display_name = edit.display_name.trim().to_owned();
        edit.tournament = edit.tournament.and_then(|event| {
            let event = event.trim();
            (!event.is_empty()).then(|| event.to_owned())
        });
        let valid = |value: &str| value.chars().count() <= 240 && !value.contains('\0');
        if edit.version < 0
            || edit.version == i64::MAX
            || !valid(&edit.display_name)
            || edit
                .tournament
                .as_deref()
                .is_some_and(|event| !valid(event))
            || edit
                .played_on
                .is_some_and(|date| !(1..=9999).contains(&date.year()))
        {
            return Err(DomainError::invalid("Invalid match metadata").into());
        }
        match self {
            Self::Sqlite(db) => db.update_match_details(id, edit).await,
            Self::Postgres(core) => {
                let facade = core.facade();
                let current = facade.get_match_metadata(id).await?;
                let update = MetadataWrite {
                    version: edit.version,
                    display_name: edit.display_name,
                    played_on: edit.played_on,
                    tournament: edit.tournament,
                    round: current.round,
                    place: current.place,
                    result_state: current.result_state,
                    white_score: current.white_score,
                    black_score: current.black_score,
                };
                Ok(facade.update_match_metadata(id, update).await?.into())
            }
        }
    }
}
