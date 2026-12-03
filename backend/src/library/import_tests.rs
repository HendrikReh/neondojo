//! Collections and match import through [`BackendFacade`], on a library alone
//! and compared with PostgreSQL, down to the rows an import writes.

use super::parity::{self, MISSING_GNUBG, OnLibrary, Transcript};
use crate::{
    api::AppState,
    databases::DatabaseWrite,
    domain_error::ErrorKind,
    engine::Engine,
    engine_matches::ENGINE_DUELS_DATABASE_ID,
    facade::BackendFacade,
    play::PAUSED_MATCHES_DATABASE_ID,
    sqlite_store::codec::{Board, Flag, Id},
};
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use std::path::PathBuf;
use uuid::Uuid;

/// Sources that convert without GNUbg: XG, BGF, SGF and OpenGammon files,
/// with and without analyses, rollouts and game results.
const SOURCES: [&str; 8] = [
    "WC2014.xg",
    "xg-rollout.xg",
    "tutorial.bgf",
    "analysis-game1.sgf",
    "game-results-match.sgf",
    "rollout-54.sgf",
    "WC2014.gnubg.sgf",
    "hedgehog-cdf-analyzed.ogxm",
];

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn write(name: &str, version: Option<i64>) -> DatabaseWrite {
    DatabaseWrite {
        name: name.into(),
        description: format!("{name} matches"),
        version,
    }
}

/// Create, rename and remove collections, and import into them.
async fn collections_and_imports(facade: &BackendFacade, t: &mut Transcript) {
    t.step("list", facade.list_databases().await).unwrap();
    let invalid = t.step("unnamed", facade.create_database(write(" ", None)).await);
    assert_eq!(invalid.unwrap_err().kind, ErrorKind::UnprocessableEntity);
    let tournaments = t
        .step(
            "create",
            facade.create_database(write("Tournaments", None)).await,
        )
        .unwrap();
    let practice = t
        .step(
            "create another",
            facade.create_database(write("Practice", None)).await,
        )
        .unwrap();
    let stale = facade
        .rename_database(
            tournaments.id,
            write("Events", Some(tournaments.version + 1)),
        )
        .await;
    assert_eq!(
        t.step("rename stale", stale).unwrap_err().kind,
        ErrorKind::Conflict
    );
    let tournaments = t
        .step(
            "rename",
            facade
                .rename_database(tournaments.id, write("Events", Some(tournaments.version)))
                .await,
        )
        .unwrap();
    let databases = facade.list_databases().await.unwrap();
    let unsorted = databases.iter().find(|d| d.is_default).unwrap();
    let renamed = facade
        .rename_database(unsorted.id, write("Inbox", Some(unsorted.version)))
        .await;
    assert_eq!(
        t.step("rename system", renamed).unwrap_err().kind,
        ErrorKind::Conflict
    );

    let mut first = None;
    for (n, source) in SOURCES.into_iter().enumerate() {
        // Alternate between the default collection and a named one.
        let target = (n % 2 == 1).then_some(tournaments.id);
        let imported = t
            .step(
                source,
                facade.import_match_path(&fixture(source), target).await,
            )
            .unwrap();
        assert!(!imported.duplicate, "{source}");
        first.get_or_insert(imported.r#match.id);
    }
    let again = t
        .step(
            "same bytes again",
            facade.import_match_path(&fixture(SOURCES[0]), None).await,
        )
        .unwrap();
    assert!(again.duplicate);
    t.step(
        "same bytes elsewhere",
        facade
            .import_match_path(&fixture(SOURCES[0]), Some(practice.id))
            .await,
    )
    .unwrap();
    for (name, target) in [
        ("into paused matches", PAUSED_MATCHES_DATABASE_ID),
        ("into engine duels", ENGINE_DUELS_DATABASE_ID),
        ("into a missing collection", Uuid::new_v4()),
    ] {
        let refused = facade
            .import_match_path(&fixture(SOURCES[2]), Some(target))
            .await;
        assert!(t.step(name, refused).is_err(), "{name}");
    }
    let missing = t.step(
        "a missing file",
        facade.import_match_path(&fixture("absent.xg"), None).await,
    );
    assert_eq!(missing.unwrap_err().kind, ErrorKind::NotFound);

    t.step("get", facade.get_match(first.unwrap()).await)
        .unwrap();
    let unknown = t.step("get unknown", facade.get_match(Uuid::new_v4()).await);
    assert_eq!(unknown.unwrap_err().kind, ErrorKind::NotFound);
    t.step("list with matches", facade.list_databases().await)
        .unwrap();

    let practice = facade
        .list_databases()
        .await
        .unwrap()
        .into_iter()
        .find(|d| d.id == practice.id)
        .unwrap();
    let kept = facade
        .delete_database(practice.id, practice.version, false)
        .await;
    assert_eq!(
        t.step("delete non-empty", kept).unwrap_err().kind,
        ErrorKind::Conflict
    );
    let system = facade
        .delete_database(unsorted.id, unsorted.version, true)
        .await;
    assert_eq!(
        t.step("delete system", system).unwrap_err().kind,
        ErrorKind::Conflict
    );
    let cleared = facade
        .empty_database(tournaments.id, tournaments.version)
        .await;
    assert_eq!(
        t.step("clear named", cleared).unwrap_err().kind,
        ErrorKind::Conflict
    );
    let stale = facade
        .delete_database(practice.id, practice.version + 1, true)
        .await;
    assert_eq!(
        t.step("delete stale", stale).unwrap_err().kind,
        ErrorKind::Conflict
    );
    let empty = t
        .step(
            "create empty",
            facade.create_database(write("Empty", None)).await,
        )
        .unwrap();
    t.step(
        "delete empty",
        facade.delete_database(empty.id, empty.version, false).await,
    )
    .unwrap();
    let bots = facade
        .list_databases()
        .await
        .unwrap()
        .into_iter()
        .find(|d| d.name == "Bot Matches")
        .unwrap();
    t.step(
        "clear empty system",
        facade.empty_database(bots.id, bots.version).await,
    )
    .unwrap();
    t.step("list at the end", facade.list_databases().await)
        .unwrap();
}

#[tokio::test]
async fn collections_and_imports_on_a_library() {
    parity::on_library(MISSING_GNUBG, |state| state, collections_and_imports).await;
}

#[sqlx::test(migrations = "./migrations")]
async fn collections_and_imports_match_postgres(pool: PgPool) {
    parity::compare(pool, MISSING_GNUBG, |state| state, collections_and_imports).await;
}

/// A library deletes a collection together with its matches, and keeps one
/// that holds matches unless asked to delete them.
#[tokio::test]
async fn a_library_deletes_a_collection_with_its_matches() {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    let events = facade.create_database(write("Events", None)).await.unwrap();
    facade
        .import_match_path(&fixture(SOURCES[0]), Some(events.id))
        .await
        .unwrap();
    let refused = facade
        .delete_database(events.id, events.version, false)
        .await
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    let kept = facade.list_databases().await.unwrap();
    assert_eq!(
        kept.iter().find(|d| d.id == events.id).unwrap().match_count,
        1
    );
    facade
        .delete_database(events.id, events.version, true)
        .await
        .unwrap();
    let left = facade.list_databases().await.unwrap();
    assert!(left.iter().all(|d| d.id != events.id));
    let matches: i64 = library
        .store()
        .read(|db| -> anyhow::Result<i64> {
            Ok(db.query_row("SELECT count(*) FROM matches", [], |row| row.get(0))?)
        })
        .await
        .unwrap();
    assert_eq!(matches, 0);

    // The schema guards the built-in collections like PostgreSQL's trigger.
    let guarded = library
        .store()
        .write(|tx| -> anyhow::Result<()> {
            assert!(
                tx.execute("DELETE FROM databases WHERE is_default", [])
                    .is_err()
            );
            assert!(
                tx.execute("UPDATE databases SET is_default = 0 WHERE is_default", [])
                    .is_err()
            );
            Ok(tx
                .execute(
                    "UPDATE databases SET description = 'kept' WHERE is_default",
                    [],
                )
                .map(drop)?)
        })
        .await;
    guarded.unwrap();
    library.close().await;
}

/// Two imports of the same file at once store it once.
#[tokio::test]
async fn concurrent_imports_of_one_file_store_it_once() {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let path = fixture(SOURCES[1]);
    let (a, b) = tokio::join!(
        library.facade.import_match_path(&path, None),
        library.facade.import_match_path(&path, None)
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a.r#match.id, b.r#match.id);
    assert!(a.duplicate != b.duplicate);
    let count: i64 = library
        .store()
        .read(|db| -> anyhow::Result<i64> {
            Ok(db.query_row("SELECT count(*) FROM matches", [], |row| row.get(0))?)
        })
        .await
        .unwrap();
    assert_eq!(count, 1);
    library.close().await;
}

/// Everything an import stores for one match, without its random ids.
#[derive(Debug, PartialEq)]
struct Stored {
    collection: String,
    filename: String,
    summary: Value,
    fingerprint: Option<Vec<u8>>,
    players: Vec<String>,
    positions: Vec<String>,
    games: Vec<String>,
    moves: Vec<String>,
    analyses: Vec<(String, Value)>,
    revised: bool,
}

fn context(values: [Option<i64>; 5]) -> String {
    format!("{values:?}")
}

async fn stored_on_postgres(pool: &PgPool) -> Vec<Stored> {
    let matches = sqlx::query(
        "SELECT m.id, d.name, m.filename, m.match_no, m.format, m.sha256, m.white, m.black,
             m.match_length, m.position_count, m.played_on::text AS played_on, m.tournament,
             m.round, m.place, m.result_state, m.white_score, m.black_score,
             m.import_warnings::text AS warnings, m.beaver_enabled, m.max_cube_value,
             m.player_source_platform, m.source_metadata_loaded, m.moves_cataloged,
             m.imported_analysis_loaded, m.games_cataloged, m.played_record_fingerprint,
             EXISTS(SELECT 1 FROM imported_analysis_revisions r WHERE r.match_id = m.id) AS revised
         FROM matches m JOIN databases d ON d.id = m.database_id ORDER BY d.name, m.filename",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let mut stored = Vec::new();
    for m in matches {
        let id: Uuid = m.get("id");
        let warnings: String = m.get("warnings");
        let summary = json!({
            "match_no": m.get::<i64, _>("match_no"),
            "format": m.get::<String, _>("format"),
            "sha256": m.get::<String, _>("sha256"),
            "players": [m.get::<String, _>("white"), m.get::<String, _>("black")],
            "length": m.get::<i32, _>("match_length"),
            "positions": m.get::<i32, _>("position_count"),
            "played_on": m.get::<Option<String>, _>("played_on"),
            "tournament": m.get::<Option<String>, _>("tournament"),
            "round": m.get::<Option<String>, _>("round"),
            "place": m.get::<Option<String>, _>("place"),
            "result": m.get::<String, _>("result_state"),
            "score": [m.get::<Option<i32>, _>("white_score"), m.get::<Option<i32>, _>("black_score")],
            "warnings": serde_json::from_str::<Value>(&warnings).unwrap(),
            "beaver": m.get::<Option<bool>, _>("beaver_enabled"),
            "max_cube": m.get::<Option<i32>, _>("max_cube_value"),
            "platform": m.get::<Option<String>, _>("player_source_platform"),
            "loaded": [
                m.get::<bool, _>("source_metadata_loaded"),
                m.get::<bool, _>("moves_cataloged"),
                m.get::<bool, _>("imported_analysis_loaded"),
                m.get::<bool, _>("games_cataloged"),
            ],
        });
        let players = sqlx::query_scalar(
            "SELECT mp.side || ' ' || a.platform || ' ' || a.name || ' ' || p.source_name
             FROM match_players mp JOIN player_aliases a ON a.id = mp.alias_id
             JOIN player_profiles p ON p.id = a.profile_id
             WHERE mp.match_id = $1 ORDER BY mp.side",
        )
        .bind(id)
        .fetch_all(pool)
        .await
        .unwrap();
        let positions = sqlx::query(
            "SELECT ordinal, game_no, ply, player, dice, board, position_id, gnubg_match_id,
                 notation, source_white_score::bigint AS w, source_black_score::bigint AS b,
                 source_crawford::int::bigint AS c, source_cube_value::bigint AS v,
                 source_cube_owner::bigint AS o
             FROM positions WHERE match_uuid = $1 ORDER BY ordinal",
        )
        .bind(id)
        .fetch_all(pool)
        .await
        .unwrap()
        .into_iter()
        .map(|p| {
            format!(
                "{} {} {} {} {:?} {:?} {} {} {} {}",
                p.get::<i32, _>("ordinal"),
                p.get::<i32, _>("game_no"),
                p.get::<i32, _>("ply"),
                p.get::<i32, _>("player"),
                p.get::<Vec<i32>, _>("dice"),
                p.get::<Vec<i32>, _>("board"),
                p.get::<String, _>("position_id"),
                p.get::<String, _>("gnubg_match_id"),
                p.get::<String, _>("notation"),
                context(["w", "b", "c", "v", "o"].map(|c| p.get::<Option<i64>, _>(c))),
            )
        })
        .collect();
        let games = sqlx::query(
            "SELECT game_no, position_count, white_score, black_score, crawford, cube_enabled
             FROM match_games WHERE match_uuid = $1 ORDER BY game_no",
        )
        .bind(id)
        .fetch_all(pool)
        .await
        .unwrap()
        .into_iter()
        .map(|g| {
            format!(
                "{} {} {} {} {} {:?}",
                g.get::<i32, _>(0),
                g.get::<i32, _>(1),
                g.get::<i32, _>(2),
                g.get::<i32, _>(3),
                g.get::<bool, _>(4),
                g.get::<Option<bool>, _>(5),
            )
        })
        .collect();
        let moves = sqlx::query(
            "SELECT mm.game_no, mm.move_no, mm.kind, mm.player, mm.notation, p.ordinal,
                 mm.board, mm.dice, mm.position_id, mm.gnubg_match_id
             FROM match_moves mm LEFT JOIN positions p ON p.id = mm.position_uuid
             WHERE mm.match_uuid = $1 ORDER BY mm.game_no, mm.move_no",
        )
        .bind(id)
        .fetch_all(pool)
        .await
        .unwrap()
        .into_iter()
        .map(|r| {
            format!(
                "{} {} {} {} {} {:?} {:?} {:?} {} {}",
                r.get::<i32, _>(0),
                r.get::<i32, _>(1),
                r.get::<String, _>(2),
                r.get::<i32, _>(3),
                r.get::<String, _>(4),
                r.get::<Option<i32>, _>(5),
                r.get::<Vec<i32>, _>(6),
                r.get::<Vec<i32>, _>(7),
                r.get::<String, _>(8),
                r.get::<String, _>(9),
            )
        })
        .collect();
        let analyses = sqlx::query(
            "SELECT a.source_ordinal, a.game_no, a.source_move_no, a.kind, p.ordinal,
                 a.data::text AS data
             FROM imported_analyses a LEFT JOIN positions p ON p.id = a.position_uuid
             WHERE a.match_uuid = $1 ORDER BY a.source_ordinal",
        )
        .bind(id)
        .fetch_all(pool)
        .await
        .unwrap()
        .into_iter()
        .map(|r| {
            (
                format!(
                    "{} {} {} {} {:?}",
                    r.get::<i32, _>(0),
                    r.get::<i32, _>(1),
                    r.get::<i32, _>(2),
                    r.get::<String, _>(3),
                    r.get::<Option<i32>, _>(4),
                ),
                serde_json::from_str(&r.get::<String, _>("data")).unwrap(),
            )
        })
        .collect();
        stored.push(Stored {
            collection: m.get("name"),
            filename: m.get("filename"),
            summary,
            fingerprint: m.get("played_record_fingerprint"),
            players,
            positions,
            games,
            moves,
            analyses,
            revised: m.get("revised"),
        });
    }
    stored
}

fn stored_on_library(db: &rusqlite::Connection) -> anyhow::Result<Vec<Stored>> {
    let mut matches = db.prepare(
        "SELECT m.id, d.name, m.filename, m.match_no, m.format, m.sha256, m.white, m.black,
             m.match_length, m.position_count, m.played_on, m.tournament, m.round, m.place,
             m.result_state, m.white_score, m.black_score, m.import_warnings, m.beaver_enabled,
             m.max_cube_value, m.player_source_platform, m.source_metadata_loaded,
             m.moves_cataloged, m.imported_analysis_loaded, m.games_cataloged,
             m.played_record_fingerprint,
             EXISTS(SELECT 1 FROM imported_analysis_revisions r WHERE r.match_id = m.id)
         FROM matches m JOIN databases d ON d.id = m.database_id ORDER BY d.name, m.filename",
    )?;
    let rows = matches.query_map([], |m| {
        let warnings: String = m.get(17)?;
        Ok((
            m.get::<_, Id>(0)?.0,
            m.get::<_, String>(1)?,
            m.get::<_, String>(2)?,
            json!({
                "match_no": m.get::<_, i64>(3)?,
                "format": m.get::<_, String>(4)?,
                "sha256": m.get::<_, String>(5)?,
                "players": [m.get::<_, String>(6)?, m.get::<_, String>(7)?],
                "length": m.get::<_, i64>(8)?,
                "positions": m.get::<_, i64>(9)?,
                "played_on": m.get::<_, Option<String>>(10)?,
                "tournament": m.get::<_, Option<String>>(11)?,
                "round": m.get::<_, Option<String>>(12)?,
                "place": m.get::<_, Option<String>>(13)?,
                "result": m.get::<_, String>(14)?,
                "score": [m.get::<_, Option<i64>>(15)?, m.get::<_, Option<i64>>(16)?],
                "warnings": serde_json::from_str::<Value>(&warnings).unwrap(),
                "beaver": m.get::<_, Option<Flag>>(18)?.map(|flag| flag.0),
                "max_cube": m.get::<_, Option<i64>>(19)?,
                "platform": m.get::<_, Option<String>>(20)?,
                "loaded": [
                    m.get::<_, Flag>(21)?.0,
                    m.get::<_, Flag>(22)?.0,
                    m.get::<_, Flag>(23)?.0,
                    m.get::<_, Flag>(24)?.0,
                ],
            }),
            m.get::<_, Option<Vec<u8>>>(25)?,
            m.get::<_, bool>(26)?,
        ))
    })?;
    let mut stored = Vec::new();
    for row in rows {
        let (id, collection, filename, summary, fingerprint, revised) = row?;
        let all = |sql: &str, f: &dyn Fn(&rusqlite::Row<'_>) -> rusqlite::Result<String>| {
            let mut statement = db.prepare(sql)?;
            let rows = statement.query_map([Id(id)], |row| f(row))?;
            anyhow::Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        };
        let players = all(
            "SELECT mp.side || ' ' || a.platform || ' ' || a.name || ' ' || p.source_name
             FROM match_players mp JOIN player_aliases a ON a.id = mp.alias_id
             JOIN player_profiles p ON p.id = a.profile_id
             WHERE mp.match_id = ?1 ORDER BY mp.side",
            &|row| row.get(0),
        )?;
        let positions = all(
            "SELECT ordinal, game_no, ply, player, die1, die2, board, position_id,
                 gnubg_match_id, notation, source_white_score, source_black_score,
                 source_crawford, source_cube_value, source_cube_owner
             FROM positions WHERE match_uuid = ?1 ORDER BY ordinal",
            &|p| {
                Ok(format!(
                    "{} {} {} {} {:?} {:?} {} {} {} {}",
                    p.get::<_, i64>(0)?,
                    p.get::<_, i64>(1)?,
                    p.get::<_, i64>(2)?,
                    p.get::<_, i64>(3)?,
                    [p.get::<_, i64>(4)?, p.get::<_, i64>(5)?],
                    p.get::<_, Board>(6)?.points(),
                    p.get::<_, String>(7)?,
                    p.get::<_, String>(8)?,
                    p.get::<_, String>(9)?,
                    context([10, 11, 12, 13, 14].map(|c| p.get::<_, Option<i64>>(c).unwrap())),
                ))
            },
        )?;
        let games = all(
            "SELECT game_no, position_count, white_score, black_score, crawford, cube_enabled
             FROM match_games WHERE match_uuid = ?1 ORDER BY game_no",
            &|g| {
                Ok(format!(
                    "{} {} {} {} {} {:?}",
                    g.get::<_, i64>(0)?,
                    g.get::<_, i64>(1)?,
                    g.get::<_, i64>(2)?,
                    g.get::<_, i64>(3)?,
                    g.get::<_, Flag>(4)?.0,
                    g.get::<_, Option<Flag>>(5)?.map(|flag| flag.0),
                ))
            },
        )?;
        let moves = all(
            "SELECT mm.game_no, mm.move_no, mm.kind, mm.player, mm.notation, p.ordinal,
                 mm.board, mm.die1, mm.die2, mm.position_id, mm.gnubg_match_id
             FROM match_moves mm LEFT JOIN positions p ON p.id = mm.position_uuid
             WHERE mm.match_uuid = ?1 ORDER BY mm.game_no, mm.move_no",
            &|r| {
                Ok(format!(
                    "{} {} {} {} {} {:?} {:?} {:?} {} {}",
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                    r.get::<_, Board>(6)?.points(),
                    [r.get::<_, i64>(7)?, r.get::<_, i64>(8)?],
                    r.get::<_, String>(9)?,
                    r.get::<_, String>(10)?,
                ))
            },
        )?;
        let mut statement = db.prepare(
            "SELECT a.source_ordinal, a.game_no, a.source_move_no, a.kind, p.ordinal, a.data
             FROM imported_analyses a LEFT JOIN positions p ON p.id = a.position_uuid
             WHERE a.match_uuid = ?1 ORDER BY a.source_ordinal",
        )?;
        let analyses = statement
            .query_map([Id(id)], |r| {
                Ok((
                    format!(
                        "{} {} {} {} {:?}",
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<i64>>(4)?,
                    ),
                    serde_json::from_str(&r.get::<_, String>(5)?).unwrap(),
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        stored.push(Stored {
            collection,
            filename,
            summary,
            fingerprint,
            players,
            positions,
            games,
            moves,
            analyses,
            revised,
        });
    }
    Ok(stored)
}

/// Import every source on both stores and compare every row the imports
/// wrote, the rows PostgreSQL derives in triggers included.
async fn imports_store_the_same_rows(pool: PgPool, gnubg: &str, sources: &[&str]) {
    let postgres = BackendFacade::new(AppState::new(pool.clone(), Engine::new(gnubg.into())));
    let library = OnLibrary::open(gnubg, |state| state).await;
    for facade in [&postgres, &library.facade] {
        let events = facade.create_database(write("Events", None)).await.unwrap();
        for (n, source) in sources.iter().enumerate() {
            let target = (n % 2 == 1).then_some(events.id);
            facade
                .import_match_path(&fixture(source), target)
                .await
                .unwrap();
        }
        // The same player names in another collection reuse their aliases.
        facade
            .import_match_path(&fixture(sources[0]), Some(events.id))
            .await
            .unwrap();
    }
    let expected = stored_on_postgres(&pool).await;
    let found = library.store().read(stored_on_library).await.unwrap();
    assert_eq!(found.len(), expected.len());
    assert!(expected.iter().any(|m| m.fingerprint.is_some()));
    assert!(expected.iter().any(|m| !m.analyses.is_empty() && m.revised));
    assert!(expected.iter().any(|m| !m.players.is_empty()));
    for (found, expected) in found.iter().zip(&expected) {
        assert_eq!(
            found, expected,
            "the library (left) stored {} differently from PostgreSQL (right)",
            expected.filename
        );
    }
    let expected_profiles: i64 = sqlx::query_scalar("SELECT count(*) FROM player_profiles")
        .fetch_one(&pool)
        .await
        .unwrap();
    let found_profiles: i64 = library
        .store()
        .read(|db| -> anyhow::Result<i64> {
            Ok(db.query_row("SELECT count(*) FROM player_profiles", [], |row| row.get(0))?)
        })
        .await
        .unwrap();
    assert_eq!(found_profiles, expected_profiles);
    library.close().await;
}

#[sqlx::test(migrations = "./migrations")]
async fn imports_store_the_same_rows_as_postgres(pool: PgPool) {
    imports_store_the_same_rows(pool, MISSING_GNUBG, &SOURCES).await;
}

/// Jellyfish and other `.mat` exports convert through GNUbg.
#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires GNUbg"]
async fn mat_imports_store_the_same_rows_as_postgres(pool: PgPool) {
    let gnubg = std::env::var("GNUBG_BIN").unwrap_or("gnubg".into());
    imports_store_the_same_rows(pool, &gnubg, &["WC2014.mat", "tutorial.mat"]).await;
}

/// The source platform rule against PostgreSQL's own trigger function.
#[sqlx::test(migrations = "./migrations")]
async fn the_player_platform_matches_postgres(pool: PgPool) {
    sqlx::query(
        "CREATE TABLE sources (n integer, place text, tournament text,
             player_source_platform text)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER platform BEFORE INSERT ON sources
         FOR EACH ROW EXECUTE FUNCTION public.set_match_player_platform()",
    )
    .execute(&pool)
    .await
    .unwrap();
    let cases: [(Option<&str>, Option<&str>); 14] = [
        (None, None),
        (Some("BackgammonGalaxy"), None),
        (Some("  backgammongalaxy.com  "), Some("Club night")),
        (Some("\tBackgammonGalaxy"), None),
        (None, Some("https://www.backgammongalaxy.com/")),
        (None, Some("https://www.BackgammonGalaxy.com/")),
        (None, Some("backgammongalaxy.com/")),
        (Some("OpenGammon"), None),
        (Some("Galaxy"), Some(" opengammon.com ")),
        (None, Some("https://opengammon.com/")),
        (Some("opengammon.com"), Some("backgammongalaxy.com")),
        (Some("Monte Carlo"), Some("World Championship")),
        (Some(""), Some("")),
        (Some("ÖPENGAMMON"), None),
    ];
    for (n, (place, tournament)) in cases.iter().enumerate() {
        sqlx::query("INSERT INTO sources (n, place, tournament) VALUES ($1, $2, $3)")
            .bind(n as i32)
            .bind(place)
            .bind(tournament)
            .execute(&pool)
            .await
            .unwrap();
    }
    let expected: Vec<String> =
        sqlx::query_scalar("SELECT player_source_platform FROM sources ORDER BY n")
            .fetch_all(&pool)
            .await
            .unwrap();
    let found: Vec<String> = cases
        .iter()
        .map(|(place, tournament)| super::derived::player_platform(*place, *tournament).to_owned())
        .collect();
    assert_eq!(found, expected);
    assert!(expected.iter().any(|p| p == "backgammongalaxy.com"));
    assert!(expected.iter().any(|p| p == "opengammon.com"));
}

/// Which play sessions keep their match out of review, against PostgreSQL's
/// expression for the same session states.
#[sqlx::test(migrations = "./migrations")]
async fn active_competitions_match_postgres(pool: PgPool) {
    let states = [
        json!({"phase": "playing", "match_length": 5}),
        json!({"phase": "playing", "match_length": 5, "play_mode": "competition"}),
        json!({"phase": "playing", "match_length": 5, "play_mode": "practice"}),
        json!({"phase": "match_over", "match_length": 5}),
        json!({"phase": "game_over", "match_length": 5}),
        json!({"phase": "game_over", "match_length": 0}),
        json!({"phase": "game_over", "match_length": "0"}),
        json!({"phase": "playing", "match_length": 0}),
        json!({"phase": "game_over"}),
        json!({"match_length": 0}),
        json!({"phase": "match_over", "play_mode": null}),
    ];
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    for state in states {
        let expected: Option<bool> = sqlx::query_scalar(concat!(
            "SELECT ",
            crate::play::active_competition_sql!("live"),
            " FROM (SELECT $1::jsonb AS state) live"
        ))
        .bind(&state)
        .fetch_one(&pool)
        .await
        .unwrap();
        let text = state.to_string();
        let found = library
            .store()
            .read(move |db| -> anyhow::Result<Option<bool>> {
                Ok(db.query_row(
                    &format!(
                        "SELECT {} FROM (SELECT ?1 AS state) live",
                        crate::play::ACTIVE_COMPETITION_SQLITE
                    ),
                    [text],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(found, expected, "{state}");
    }
    library.close().await;
}
