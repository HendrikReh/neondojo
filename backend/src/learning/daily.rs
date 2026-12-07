//! Daily allowance for flashcards that have never been reviewed.
//!
//! Reviews that are due are always offered. A new card counts against the
//! allowance on the local day of its first review.
use crate::api::AppState;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::api::{ApiResult, ErrorBody};
#[cfg(any(test, feature = "postgres-reference"))]
use crate::json_errors::Json;
#[cfg(any(test, feature = "postgres-reference"))]
use axum::{Router, extract::State, routing::get};
use chrono::{DateTime, Local, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::PgExecutor;
#[cfg(any(test, feature = "postgres-reference"))]
use utoipa::{OpenApi, ToSchema};

pub(super) const MAX_NEW_CARDS_PER_DAY: i32 = 1000;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(deny_unknown_fields)]
pub struct LearningPreferences {
    /// New flashcards introduced per local day; 0 pauses new cards.
    #[cfg_attr(
        any(test, feature = "postgres-reference"),
        schema(minimum = 0, maximum = 1000)
    )]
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

#[cfg(any(test, feature = "postgres-reference"))]
pub(super) async fn allowance(
    executor: impl PgExecutor<'_>,
) -> Result<NewCardAllowance, sqlx::Error> {
    let (per_day, introduced_today): (i32, i64) = sqlx::query_as(
        "SELECT (SELECT new_cards_per_day FROM learning_preferences),
                (SELECT count(DISTINCT r.card_id) FROM card_reviews r
                 WHERE r.reviewed_at >= $1
                   AND NOT EXISTS (SELECT 1 FROM card_reviews earlier
                                   WHERE earlier.card_id = r.card_id
                                     AND earlier.reviewed_at < $1)
                   AND NOT EXISTS (SELECT 1 FROM anki_received_reviews a
                                   WHERE a.card_id = r.card_id
                                     AND a.review_id <= floor(extract(epoch FROM r.reviewed_at) * 1000)::bigint))",
    )
    .bind(local_day_start())
    .fetch_one(executor)
    .await?;
    Ok(NewCardAllowance {
        per_day,
        introduced_today,
    })
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/study/learning-preferences", get(read).put(write))
}

pub(crate) async fn read_preferences(
    state: &AppState,
) -> Result<LearningPreferences, crate::domain_error::DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let new_cards_per_day = super::reviews::sqlite::new_cards_per_day(library).await?;
            Ok(LearningPreferences { new_cards_per_day })
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let new_cards_per_day =
                sqlx::query_scalar("SELECT new_cards_per_day FROM learning_preferences")
                    .fetch_one(pool)
                    .await
                    .map_err(anyhow::Error::from)?;
            Ok(LearningPreferences { new_cards_per_day })
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path = "/api/study/learning-preferences", operation_id = "get_learning_preferences",
    responses((status = 200, body = LearningPreferences)), tag = "Learning")]
async fn read(State(state): State<AppState>) -> ApiResult<Json<LearningPreferences>> {
    Ok(Json(read_preferences(&state).await?))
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
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            super::reviews::sqlite::set_new_cards_per_day(library, body.new_cards_per_day).await?;
            Ok(body)
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            sqlx::query("UPDATE learning_preferences SET new_cards_per_day=$1, updated_at=now()")
                .bind(body.new_cards_per_day)
                .execute(pool)
                .await
                .map_err(anyhow::Error::from)?;
            Ok(body)
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(put, path = "/api/study/learning-preferences", request_body = LearningPreferences,
    responses((status = 200, body = LearningPreferences), (status = 422, body = ErrorBody)),
    tag = "Learning")]
async fn write(
    State(state): State<AppState>,
    Json(body): Json<LearningPreferences>,
) -> ApiResult<Json<LearningPreferences>> {
    Ok(Json(write_preferences(&state, body).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(OpenApi)]
#[openapi(paths(read, write), components(schemas(LearningPreferences)))]
pub struct DailyDoc;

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

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn allowance_excludes_cards_reviewed_in_anki_before_first_neondojo_review(
        pool: sqlx::PgPool,
    ) {
        use serde_json::json;
        use uuid::Uuid;

        let now = Utc::now();
        let insert_card_and_review =
            |card: Uuid, signature: &'static str, anki_count: i32, reviewed_at: DateTime<Utc>| {
                let pool = pool.clone();
                async move {
                    let session = Uuid::new_v4();
                    let request = Uuid::new_v4();
                    sqlx::query(
                    "INSERT INTO learning_cards(id,signature,payload,due_at,version,review_count,anki_review_count)
                     VALUES($1,$2,'{}',$3,1,1,$4)",
                )
                .bind(card)
                .bind(signature)
                .bind(reviewed_at)
                .bind(anki_count)
                .execute(&pool)
                .await
                .unwrap();
                    sqlx::query(
                    "INSERT INTO review_sessions(id,card_id,card_version,expires_at) VALUES($1,$2,0,$3)",
                )
                .bind(session)
                .bind(card)
                .bind(reviewed_at + chrono::Duration::days(1))
                .execute(&pool)
                .await
                .unwrap();
                    sqlx::query("INSERT INTO card_reviews VALUES($1,$2,$3,'good',$4,$5)")
                        .bind(card)
                        .bind(request)
                        .bind(session)
                        .bind(json!({"interval_seconds":86400,"difficulty":5.0}))
                        .bind(reviewed_at)
                        .execute(&pool)
                        .await
                        .unwrap();
                }
            };

        // 1. Card reviewed in Anki before its first NeonDojo review today: NOT counted as new.
        let anki_first = Uuid::new_v4();
        insert_card_and_review(anki_first, "anki-first", 1, now).await;
        sqlx::query(
            "INSERT INTO anki_received_reviews(card_id,review_id,rating) VALUES($1,$2,'good')",
        )
        .bind(anki_first)
        .bind((now - chrono::Duration::hours(2)).timestamp_millis())
        .execute(&pool)
        .await
        .unwrap();

        // 2. Truly new card reviewed in NeonDojo first today, then synced from Anki later: STILL counted.
        let neondojo_first = Uuid::new_v4();
        insert_card_and_review(neondojo_first, "neondojo-first", 1, now).await;
        sqlx::query(
            "INSERT INTO anki_received_reviews(card_id,review_id,rating) VALUES($1,$2,'good')",
        )
        .bind(neondojo_first)
        .bind((now + chrono::Duration::minutes(5)).timestamp_millis())
        .execute(&pool)
        .await
        .unwrap();

        // 3. Truly new card with no Anki history: counted.
        let pure_new = Uuid::new_v4();
        insert_card_and_review(pure_new, "pure-new", 0, now).await;

        let current = allowance(&pool).await.unwrap();
        assert_eq!(current.introduced_today, 2);
    }
}
