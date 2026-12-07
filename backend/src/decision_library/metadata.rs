use super::DecisionLibrary;
use crate::{databases::DatabaseMatch, domain_error::DomainError};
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
        self.0.match_details(id).await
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
        self.0.update_match_details(id, edit).await
    }
}
