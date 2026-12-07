use super::*;


/// [`require_review_available`] on the store `state` runs on.
pub(crate) async fn require_review_available_in(state: &AppState, match_id: Uuid) -> ApiResult<()> {
    {
            state.library()
                .read(move |db| require_review_available_sqlite(db, match_id))
                .await
        }
}

/// [`require_review_available_in`] inside a library read or write.
pub(crate) fn require_review_available_sqlite(
    db: &rusqlite::Connection,
    match_id: Uuid,
) -> ApiResult<()> {
    if review_blocked(db, match_id)? {
        return Err(ApiError::invalid(
            "Complete the competition match before requesting analysis",
        ));
    }
    Ok(())
}

/// [`finished_session_sql`] on a library. SQLite's `->>` keeps a JSON number
/// a number, so `match_length` is compared as text the way PostgreSQL reads it.
macro_rules! finished_session_sqlite {
    ($session:literal) => {
        concat!(
            "(",
            $session,
            ".state->>'phase' = 'match_over' OR (CAST(",
            $session,
            ".state->>'match_length' AS TEXT) = '0' AND ",
            $session,
            ".state->>'phase' = 'game_over'))"
        )
    };
}
pub(crate) use finished_session_sqlite;

/// [`active_competition_sql`] on a library.
macro_rules! active_competition_sqlite {
    ($session:literal) => {
        concat!(
            "(coalesce(",
            $session,
            ".state->>'play_mode', 'competition') = 'competition' AND NOT ",
            $crate::play::finished_session_sqlite!($session),
            ")"
        )
    };
}
pub(crate) use active_competition_sqlite;

/// [`active_competition_sqlite`] for a `play_sessions` row named `live`.
pub(crate) const ACTIVE_COMPETITION_SQLITE: &str = active_competition_sqlite!("live");

/// [`review_blocked_sql`] on a library.
pub(crate) fn review_blocked(db: &rusqlite::Connection, match_id: Uuid) -> anyhow::Result<bool> {
    Ok(db.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM play_sessions live
             WHERE live.library_match_id = ?1 AND {ACTIVE_COMPETITION_SQLITE})"
        ),
        [crate::sqlite_store::codec::Id(match_id)],
        |row| row.get(0),
    )?)
}

/// Whether a session's result is final: the match is over, or a money game is.
/// SQL reads the same rule from `finished_session_sql!`.
pub(super) fn finished(session: &PlaySession) -> bool {
    matches!(session.phase, PlayPhase::MatchOver) || super::reports::money_finished(session)
}







/// [`require_position_review_available`] on the store `state` runs on.
pub(crate) async fn require_position_review_available_in(
    state: &AppState,
    position_id: Uuid,
) -> ApiResult<()> {
    {
            let match_id: Option<Uuid> = state.library()
                .read(move |db| -> anyhow::Result<_> {
                    use rusqlite::OptionalExtension as _;
                    Ok(db
                        .query_row(
                            "SELECT match_uuid FROM positions WHERE id = ?1",
                            [crate::sqlite_store::codec::Id(position_id)],
                            |row| row.get::<_, crate::sqlite_store::codec::Id>(0),
                        )
                        .optional()?
                        .map(Uuid::from))
                })
                .await?;
            match match_id {
                Some(match_id) => require_review_available_in(state, match_id).await,
                None => Ok(()),
            }
        }
}

/// [`require_job_review_available`] on the store `state` runs on.
pub(crate) async fn require_job_review_available_in(
    state: &AppState,
    job: &crate::model::Job,
) -> ApiResult<()> {
    if let Some(match_id) = job.match_uuid {
        require_review_available_in(state, match_id).await?;
    }
    if let Some(position_id) = job.position_uuid {
        require_position_review_available_in(state, position_id).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const SOURCE: &str = "(;GM[6]FF[4]PW[Alice]PB[Bob]MI[length:7][ws:0][bs:0];W[31hefe];B[42qusu])\n(;GM[6]FF[4]MI[length:7][ws:1][bs:0];W[31hefe];B[42qusu])";

    fn state(play_mode: &str, phase: &str, match_length: i32) -> Value {
        crate::play::test_session_json(
            Uuid::new_v4(),
            json!({
                "version": 0,
                "match_length": match_length,
                "play_mode": play_mode,
                "position": {"id": Uuid::new_v4(), "match_uuid": Uuid::new_v4(), "ordinal": 0,
                    "game_no": 1, "ply": 0, "player": 0, "dice": [3, 1], "board": vec![0; 26],
                    "position_id": "", "gnubg_match_id": "", "notation": ""},
                "phase": phase,
            }),
        )
    }

    /// A match with an analysis of each kind `analysis_catalog_sources` lists.
    async fn analyzed_match(pool: &sqlx::PgPool) -> Uuid {
        let id = crate::store::import_match(
            pool,
            "bot.sgf",
            "sgf",
            SOURCE.as_bytes(),
            SOURCE,
            &crate::import::parse_sgf(SOURCE).unwrap(),
        )
        .await
        .unwrap()
        .r#match
        .id;
        let position: Uuid =
            sqlx::query_scalar("SELECT id FROM positions WHERE match_uuid=$1 AND ordinal=0")
                .bind(id)
                .fetch_one(pool)
                .await
                .unwrap();
        sqlx::query("INSERT INTO imported_analyses(match_uuid,position_uuid,source_ordinal,game_no,source_move_no,kind,data) VALUES($1,$2,0,1,1,'checker',$3)")
            .bind(id)
            .bind(position)
            .bind(json!({"candidates": [{"equity": 0.1}]}))
            .execute(pool)
            .await
            .unwrap();
        let snapshot = crate::settings::EngineSnapshot::gnubg("/missing/gnubg");
        let analysis = crate::store::create_job(pool, position, "analysis", 1, &snapshot)
            .await
            .unwrap();
        let game = crate::store::create_match_job_scoped(pool, id, 1, 1, Some(1), &snapshot)
            .await
            .unwrap();
        sqlx::query("INSERT INTO match_analysis_games(job_id,game_no,summary) VALUES($1,1,$2)")
            .bind(game.id)
            .bind(json!({"completed_games": 1, "total_games": 1}))
            .execute(pool)
            .await
            .unwrap();
        for (job, result) in [
            (analysis.id, json!({"candidates": [{"rank": 1}]})),
            (game.id, json!({})),
        ] {
            sqlx::query("UPDATE jobs SET status='completed',result=$2 WHERE id=$1")
                .bind(job)
                .bind(result)
                .execute(pool)
                .await
                .unwrap();
        }
        id
    }


    #[test]
    fn the_rule_is_written_once() {
        fn scan(dir: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    scan(&path, found);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && std::fs::read_to_string(&path)
                        .unwrap()
                        .contains(concat!("->>'phase'", "='game_over'"))
                {
                    found.push(path.file_name().unwrap().to_string_lossy().into_owned());
                }
            }
        }
        let mut found = Vec::new();
        scan(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut found,
        );
        assert_eq!(
            found,
            ["review_gate.rs"],
            "use finished_session_sql!, active_competition_sql! or review_blocked_sql!"
        );
    }
}
