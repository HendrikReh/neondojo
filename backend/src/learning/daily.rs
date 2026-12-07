//! Daily allowance for flashcards that have never been reviewed.
//!
//! Reviews that are due are always offered. A new card counts against the
//! allowance on the local day of its first review.
use crate::api::AppState;
use chrono::{DateTime, Local, NaiveTime, Utc};
use serde::{Deserialize, Serialize};

pub(super) const MAX_NEW_CARDS_PER_DAY: i32 = 1000;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LearningPreferences {
    /// New flashcards introduced per local day; 0 pauses new cards.
    pub new_cards_per_day: i32,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct NewCardAllowance {
    pub(super) per_day: i32,
    pub(super) introduced_today: i64,
}

impl NewCardAllowance {
    pub(super) fn remaining(self) -> i64 {
        (i64::from(self.per_day) - self.introduced_today).max(0)
    }
}

/// Start of the current day on the computer that runs NeonDojo.
pub(super) fn local_day_start() -> DateTime<Utc> {
    let now = Local::now();
    now.with_time(NaiveTime::MIN)
        .earliest()
        .unwrap_or(now)
        .with_timezone(&Utc)
}



pub(crate) async fn read_preferences(
    state: &AppState,
) -> Result<LearningPreferences, crate::domain_error::DomainError> {
    {let library = state.library(); 
            let new_cards_per_day = super::reviews::sqlite::new_cards_per_day(library).await?;
            Ok(LearningPreferences { new_cards_per_day })
        }
}


pub(crate) async fn write_preferences(
    state: &AppState,
    body: LearningPreferences,
) -> Result<LearningPreferences, crate::domain_error::DomainError> {
    if !(0..=MAX_NEW_CARDS_PER_DAY).contains(&body.new_cards_per_day) {
        return Err(crate::domain_error::DomainError::invalid(
            "new_cards_per_day must be between 0 and 1000",
        ));
    }
    {
            super::reviews::sqlite::set_new_cards_per_day(state.library(), body.new_cards_per_day).await?;
            Ok(body)
        }
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowance_never_goes_negative() {
        let allowance = |per_day, introduced_today| NewCardAllowance {
            per_day,
            introduced_today,
        };
        assert_eq!(allowance(10, 3).remaining(), 7);
        assert_eq!(allowance(10, 12).remaining(), 0);
        assert_eq!(allowance(0, 0).remaining(), 0);
        assert!(local_day_start() <= Utc::now());
    }

}
