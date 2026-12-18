use super::{
    Library,
    functions::{analysis_has_values, checker_pips, match_context},
    open,
};
use crate::{
    backgammon::ids::match_id,
    sqlite_store::codec::{Board, Id},
};
use anyhow::Result;
use serde_json::json;
use std::path::PathBuf;
use uuid::Uuid;

struct Fixture {
    _directory: tempfile::TempDir,
    path: PathBuf,
}

fn fixture() -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("library.sqlite3");
    Fixture {
        _directory: directory,
        path,
    }
}

#[tokio::test]
async fn a_new_library_holds_every_table_and_its_seed_rows() -> Result<()> {
    let fixture = fixture();
    let library = open(fixture.path.clone()).await?;
    library.close().await?;
    // The second open finds the finished schema.
    let library = open(fixture.path.clone()).await?;
    let (tables, collections, counters, dangling) = library
        .read(|db| -> Result<_> {
            let texts = |sql: &str| -> Result<Vec<String>> {
                let mut statement = db.prepare(sql)?;
                let rows = statement.query_map([], |row| row.get(0))?;
                Ok(rows.collect::<rusqlite::Result<_>>()?)
            };
            Ok((
                texts(
                    "SELECT name FROM sqlite_schema
                     WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\'",
                )?,
                texts(
                    "SELECT name || CASE WHEN is_system THEN ' (system)' ELSE '' END
                     FROM databases ORDER BY id",
                )?,
                texts("SELECT name || ' = ' || value FROM counters ORDER BY name")?,
                texts("SELECT \"table\" FROM pragma_foreign_key_check")?,
            ))
        })
        .await?;
    assert_eq!(tables.len(), 89);
    assert!(tables.iter().any(|name| name == "match_review_states"));
    assert!(tables.iter().any(|name| name == "match_pr_overrides"));
    assert!(tables.iter().any(|name| name == "match_luck"));
    assert!(tables.iter().any(|name| name == "annotation_tags"));
    assert_eq!(
        collections,
        [
            "My matches",
            "Saved positions",
            "Bot Matches (system)",
            "Paused Matches (system)",
            "Engine Duels (system)",
            "Unsorted (system)",
        ]
    );
    assert_eq!(
        counters,
        ["benchmark_runs.queue_no = 0", "matches.match_no = 0"]
    );
    assert!(dangling.is_empty());
    library.close().await
}

#[tokio::test]
async fn upgrading_annotation_tags_from_version_11_preserves_notes() -> Result<()> {
    use crate::sqlite_store::{Schema, Store, codec::Json};
    static V11: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(11).0,
        ..super::SCHEMA
    };
    let fixture = fixture();
    let v11 = Store::open(fixture.path.clone(), &V11).await?;
    v11.write(|tx| -> Result<()> {
        tx.execute_batch(
            "INSERT INTO matches
                 (id, filename, format, sha256, white, black, match_length, position_count,
                  created_at, match_no, original, sgf)
             VALUES (zeroblob(16), 'match.sgf', 'sgf', 'old', 'White', 'Black',
                     7, 0, 0, 1, x'', '');
             INSERT INTO annotations
                 (id, match_uuid, tags, comment, version, updated_at, search_text)
             VALUES (zeroblob(16), zeroblob(16),
                     json_array('Opening', '  ÜBER  ANALYSE  ', 'über analyse'),
                     'Keep this note', 6, 125, 'old search text');",
        )?;
        Ok(())
    })
    .await?;
    v11.close().await?;

    let upgraded = Library::open_existing(fixture.path.clone()).await?;
    upgraded
        .store()
        .read(|db| -> Result<()> {
            let (tags, comment, version, updated_at, search_text) = db.query_row(
                "SELECT tags, comment, version, updated_at, search_text FROM annotations",
                [],
                |row| {
                    Ok((
                        row.get::<_, Json<Vec<String>>>(0)?.0,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, String>(4)?,
                    ))
                },
            )?;
            assert_eq!(tags, ["opening", "über analyse"]);
            assert_eq!(comment, "Keep this note");
            assert_eq!(version, 6);
            assert_eq!(updated_at, 125);
            assert_eq!(search_text, "keep this note opening über analyse");
            let names = db
                .prepare("SELECT name FROM annotation_tags ORDER BY name")?
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert!(names.contains(&"über analyse".into()));
            assert!(names.contains(&"backgame".into()));
            assert!(!names.contains(&"Opening".into()));
            Ok(())
        })
        .await?;
    upgraded.close().await
}

#[tokio::test]
async fn upgrading_v12_tags_keeps_the_catalog_and_adds_optional_colors() -> Result<()> {
    use crate::sqlite_store::{Schema, Store};
    static V12: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(12).0,
        ..super::SCHEMA
    };
    let fixture = fixture();
    let v12 = Store::open(fixture.path.clone(), &V12).await?;
    v12.write(|tx| -> Result<()> {
        tx.execute_batch(
            "DELETE FROM annotation_tags WHERE name = 'opening';
             INSERT INTO annotation_tags(name) VALUES ('my training');",
        )?;
        Ok(())
    })
    .await?;
    v12.close().await?;

    let library = Library::open_existing(fixture.path.clone()).await?;
    library
        .store()
        .read(|db| -> Result<()> {
            let has_color: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('annotation_tags') WHERE name = 'color')",
                [],
                |row| row.get(0),
            )?;
            assert!(has_color, "tag catalog needs an optional color");
            let entries = db
                .prepare("SELECT name, color FROM annotation_tags WHERE name IN ('opening', 'my training')")?
                .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert_eq!(entries, [("my training".into(), None)]);
            Ok(())
        })
        .await?;
    library.close().await
}

#[tokio::test]
async fn upgrading_v14_preserves_exact_dates_and_accepts_a_played_year() -> Result<()> {
    use crate::sqlite_store::{Schema, Store};

    static V14: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(14).0,
        ..super::SCHEMA
    };
    let fixture = fixture();
    let v14 = Store::open(fixture.path.clone(), &V14).await?;
    v14.write(|tx| -> Result<()> {
        tx.execute_batch(
            "INSERT INTO matches
                 (id, filename, format, sha256, white, black, match_length, position_count,
                  created_at, match_no, played_on, original, sgf)
             VALUES (zeroblob(16), 'match.sgf', 'sgf', 'old', 'White', 'Black',
                     7, 0, 0, 1, '2016-02-29', x'01', '');
             INSERT INTO annotations
                 (id, match_uuid, tags, comment, version, updated_at, search_text)
             VALUES (zeroblob(16), zeroblob(16), '[]', 'Keep this note', 1, 0, 'keep this note');
             INSERT INTO player_profiles (id, source_name, country_code, birth_year)
             VALUES (zeroblob(16), 'White', 'DEU', 1980);",
        )?;
        Ok(())
    })
    .await?;
    v14.close().await?;

    let library = Library::open_existing(fixture.path.clone()).await?;
    library
        .store()
        .write(|tx| -> Result<()> {
            let (played, comment, original): (String, String, Vec<u8>) = tx.query_row(
                "SELECT m.played_on, a.comment, m.original
                 FROM matches m JOIN annotations a ON a.match_uuid = m.id",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            assert_eq!(played, "2016-02-29");
            assert_eq!(comment, "Keep this note");
            assert_eq!(original, [1]);
            assert_eq!(tx.execute("UPDATE matches SET played_on = '1998'", [])?, 1);
            Ok(())
        })
        .await?;
    library.close().await?;

    let library = open(fixture.path.clone()).await?;
    library
        .read(|db| -> Result<()> {
            let played: String =
                db.query_row("SELECT played_on FROM matches", [], |row| row.get(0))?;
            assert_eq!(played, "1998");
            let player: (String, i64) = db.query_row(
                "SELECT country_code, birth_year FROM player_profiles",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert_eq!(player, ("DEU".into(), 1980));
            let integrity: String =
                db.pragma_query_value(None, "integrity_check", |row| row.get(0))?;
            assert_eq!(integrity, "ok");
            assert!(
                db.prepare("PRAGMA foreign_key_check")?
                    .query([])?
                    .next()?
                    .is_none()
            );
            Ok(())
        })
        .await?;
    library.close().await
}

#[tokio::test]
async fn upgrading_v15_rebuilds_the_decision_index_and_adds_match_luck() -> Result<()> {
    use crate::sqlite_store::{Schema, Store};

    static V15: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(15).0,
        ..super::SCHEMA
    };
    let fixture = fixture();
    let v15 = Store::open(fixture.path.clone(), &V15).await?;
    v15.write(|tx| -> Result<()> {
        tx.execute_batch(
            "INSERT INTO matches
                 (id, filename, format, sha256, white, black, match_length, position_count,
                  created_at, match_no, played_on, original, sgf)
             VALUES (zeroblob(16), 'match.sgf', 'sgf', 'old', 'White', 'Black',
                     7, 0, 0, 1, '2016', x'01', '');
             INSERT INTO decision_index_matches (match_id, fingerprint, indexed_at)
             VALUES (zeroblob(16), 'old', 0);
             INSERT INTO decision_index (match_id, seq, game_no, decision_no, player_name,
                 question_kind, game_plan, opportunity, mistake_kind, equity_loss, match_length,
                 away_own, away_opponent, cube_value, cube_owner, played_on, hit)
             VALUES (zeroblob(16), 0, 1, 1, 'white', 'checker', 'opening', 'checker',
                 'checker', 0.1, 7, 7, 7, 1, 'centered', '2016', '{}');",
        )?;
        Ok(())
    })
    .await?;
    v15.close().await?;

    let library = Library::open_existing(fixture.path.clone()).await?;
    library
        .store()
        .write(|tx| -> Result<()> {
            // The derived index starts empty, so every match is indexed again.
            let (entries, rows): (i64, i64) = tx.query_row(
                "SELECT (SELECT count(*) FROM decision_index_matches),
                        (SELECT count(*) FROM decision_index)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert_eq!((entries, rows), (0, 0));
            let columns = tx
                .prepare("SELECT name FROM pragma_table_info('decision_index') ORDER BY cid")?
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert_eq!(
                &columns[columns.len() - 4..],
                ["theme", "theme_notes", "played_on", "hit"],
                "the large JSON stays last"
            );
            tx.execute_batch(
                "INSERT INTO decision_index_matches (match_id, fingerprint, indexed_at)
                 VALUES (zeroblob(16), 'new', 0);
                 INSERT INTO decision_index (match_id, seq, game_no, decision_no, player_name,
                     question_kind, game_plan, opportunity, mistake_kind, equity_loss,
                     match_length, away_own, away_opponent, cube_value, cube_owner, theme,
                     theme_notes, played_on, hit)
                 VALUES (zeroblob(16), 0, 1, 1, 'white', 'checker', 'opening', 'checker',
                     'checker', 0.1, 7, 7, 7, 1, 'centered', 'hitting', 1, '2016', '{}');
                 INSERT INTO match_luck (match_id, source_revision, method, engine_fingerprint,
                     white_rolls, black_rolls, skipped_rolls, white_luck, black_luck,
                     computed_at, games)
                 VALUES (zeroblob(16), 1, 'm', 'f', 1, 1, 0, 0.1, -0.1, 0, '[]');",
            )?;
            assert!(
                tx.execute(
                    "UPDATE decision_index SET theme = 'unknown' WHERE seq = 0",
                    []
                )
                .is_err()
            );
            // Deleting the match removes its luck.
            tx.execute("DELETE FROM matches", [])?;
            let luck: i64 =
                tx.query_row("SELECT count(*) FROM match_luck", [], |row| row.get(0))?;
            assert_eq!(luck, 0);
            Ok(())
        })
        .await?;
    library.close().await
}

#[tokio::test]
async fn upgrading_backfills_anki_home_and_preserves_a_moved_membership() -> Result<()> {
    use crate::sqlite_store::{Schema, Store};
    static V4: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(4).0,
        ..super::SCHEMA
    };
    static V7: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(7).0,
        ..super::SCHEMA
    };
    let fixture = fixture();
    let v4 = Store::open(fixture.path.clone(), &V4).await?;
    let card = Uuid::new_v4();
    let home = Uuid::new_v4();
    let other = Uuid::new_v4();
    v4.write(move |tx| -> Result<()> {
        tx.execute_batch(
            "INSERT INTO anki_source_packages VALUES('package');
             INSERT INTO anki_note_types VALUES ('package',1,'{}');
             INSERT INTO anki_notes VALUES ('package','guid',1,1,0,0,0,0,0,'','','prompt');
             INSERT INTO anki_package_decks VALUES ('package',123,'Home',NULL),('package',234,'Filtered',NULL);
             INSERT INTO anki_collection_timing VALUES ('package',0,NULL,4);
             INSERT INTO anki_card_schedules VALUES ('package',567,1,123,0,0,-1,2,2,10,5,2500,1,0,0,0,0,0,'');",
        )?;
        tx.execute("INSERT INTO decks(id,name,created_at) VALUES(?1,'Home',0),(?2,'Moved',0)",
            rusqlite::params![Id(home),Id(other)])?;
        tx.execute("INSERT INTO anki_source_decks VALUES('Home',?)",[Id(home)])?;
        tx.execute("INSERT INTO learning_cards(id,signature,payload,due_at,created_at,updated_at)
                    VALUES(?,'anki:guid:1','{}',0,0,0)",[Id(card)])?;
        tx.execute("INSERT INTO anki_imported_progress VALUES(?,'package',567,NULL)",[Id(card)])?;
        tx.execute("INSERT INTO deck_cards VALUES(?,?)",rusqlite::params![Id(other),Id(card)])?;
        Ok(())
    }).await?;
    v4.close().await?;
    let v7 = Store::open(fixture.path.clone(), &V7).await?;
    v7.read(move |db| -> Result<()> {
        let home: (String, i64, i64) = db.query_row(
            "SELECT package,source_id,source_card_id FROM anki_card_homes WHERE card_id=?",
            [Id(card)],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        assert_eq!(home, ("package".into(), 123, 567));
        Ok(())
    })
    .await?;
    v7.close().await?;
    let upgraded = Library::open_existing(fixture.path).await?;
    upgraded
        .store()
        .read(move |db| -> Result<()> {
            let removed = db.query_row(
                "SELECT deck_id FROM removed_deck_memberships WHERE card_id=?",
                [Id(card)],
                |r| r.get::<_, Id>(0),
            )?;
            assert_eq!(removed.0, home);
            assert!(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM deck_cards WHERE deck_id=? AND card_id=?)",
                rusqlite::params![Id(other), Id(card)],
                |r| r.get::<_, bool>(0)
            )?);
            Ok(())
        })
        .await?;
    upgraded.close().await
}

#[tokio::test]
async fn previous_versions_upgrade_without_changing_reviewed_cards_or_anki_notes() -> Result<()> {
    use crate::sqlite_store::{Schema, SnapshotSchema, Store, validate_snapshot};
    static V1: Schema = Schema {
        steps: &[super::version_1],
        latest_unreleased: false,
        ..super::SCHEMA
    };
    static V2: Schema = Schema {
        steps: &[super::version_1, super::version_2],
        ..V1
    };
    static V3: Schema = Schema {
        steps: &[super::version_1, super::version_2, super::version_3],
        ..V1
    };
    static V4: Schema = Schema {
        steps: &[
            super::version_1,
            super::version_2,
            super::version_3,
            super::version_4,
        ],
        ..V1
    };
    static V5: Schema = Schema {
        steps: &[
            super::version_1,
            super::version_2,
            super::version_3,
            super::version_4,
            super::version_5,
        ],
        ..V1
    };
    static V6: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(6).0,
        ..V1
    };
    static V7: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(7).0,
        ..V1
    };
    static V8: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(8).0,
        ..V1
    };
    static V9: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(9).0,
        ..V1
    };
    static V10: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(10).0,
        ..V1
    };
    static V16: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(16).0,
        ..V1
    };
    for (schema, has_source) in [
        (&V1, false),
        (&V1, true),
        (&V2, true),
        (&V3, true),
        (&V4, true),
        (&V5, true),
        (&V6, true),
        (&V7, true),
        (&V8, true),
        (&V9, true),
        (&V10, true),
        (&V16, true),
    ] {
        let fixture = fixture();
        let store = Store::open(fixture.path.clone(), schema).await?;
        store
            .write(move |tx| -> Result<()> {
                tx.execute_batch(
                    "INSERT INTO learning_cards
                 (id, signature, payload, due_at, created_at, updated_at, review_count)
                 VALUES (zeroblob(16), 'old', '{}', 0, 0, 0, 7);
                 INSERT INTO anki_card_faces VALUES (zeroblob(16), 'pkg', '', 'Q', 'A', 1);",
                )?;
                if schema.steps.len() == 10 {
                    tx.execute_batch(
                        "INSERT INTO matches
                         (id, filename, format, sha256, white, black, match_length, position_count,
                          created_at, match_no, played_on, tournament, original, sgf)
                         VALUES (zeroblob(16), 'match.sgf', 'sgf', 'old', 'White', 'Black',
                                 7, 0, 0, 1, '2026-01-03', 'Winter Open', x'', '')",
                    )?;
                }
                if has_source {
                    if schema.steps.len() == 1 {
                        tx.execute_batch(include_str!("schema_v2.sql"))?;
                    }
                    tx.execute_batch(
                        "INSERT INTO anki_source_packages VALUES ('pkg');
                     INSERT INTO anki_note_types VALUES ('pkg', 1, '{}');
                     INSERT INTO anki_notes VALUES
                     ('pkg','guid',1,1,0,0,0,0,0,'',' original ','value');
                     INSERT INTO anki_card_notes(card_id,package,guid) VALUES (zeroblob(16),'pkg','guid');",
                    )?;
                }
                Ok(())
            })
            .await?;
        if !has_source || schema.steps.len() >= 2 {
            // Backups from each released schema remain eligible for restore.
            store
                .read(|db| -> Result<_> {
                    assert!(matches!(
                        validate_snapshot(db, &super::SCHEMA)?,
                        SnapshotSchema::Compatible
                    ));
                    Ok(())
                })
                .await?;
        }
        store.close().await?;
        if schema.steps.len() == 1 && !has_source {
            // Exercise the first real app open and verify the snapshot survives it.
            Library::open_existing(fixture.path.clone())
                .await?
                .close()
                .await?;
            Library::open_existing(fixture.path.clone())
                .await?
                .close()
                .await?;
            let backups: Vec<_> = std::fs::read_dir(fixture.path.parent().unwrap())?
                .collect::<std::io::Result<Vec<_>>>()?
                .into_iter()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "neondojo-sqlite"))
                .collect();
            assert_eq!(backups.len(), 1);
            let backup = backups.into_iter().next().unwrap();
            {
                let saved = rusqlite::Connection::open_with_flags(
                    &backup,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                )?;
                let row: (i64, i64, String) = saved.query_row(
                    "SELECT user_version,(SELECT review_count FROM learning_cards),journal_mode
                     FROM pragma_user_version,pragma_journal_mode",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?;
                assert_eq!(row, (1, 7, "delete".into()));
            }
            let active = Library::open(fixture.path.with_file_name("destination.sqlite3")).await?;
            let mut staged = active
                .stage_restore(backup, "/missing/gnubg".into())
                .await?;
            active
                .activate_restore(&mut staged, "/missing/gnubg")
                .await?;
            active.store().read(|db| -> Result<()> {
                let (reviews, front):(i64,String) = db.query_row(
                    "SELECT review_count,front FROM learning_cards JOIN anki_card_faces ON id=card_id",
                    [],|r|Ok((r.get(0)?,r.get(1)?)))?;
                assert_eq!((reviews, front),(7,"Q".into()));
                Ok(())
            }).await?;
            active.close().await?;
        } else {
            open(fixture.path.clone()).await?.close().await?;
        }
        let upgraded = open(fixture.path.clone()).await?;
        upgraded
            .read(move |db| -> Result<()> {
                let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
                assert_eq!(version as usize, super::SCHEMA.steps.len());
                if schema.steps.len() == 10 {
                    let match_row = db.query_row(
                        "SELECT m.white, m.tournament, m.played_on, pr.white_pr
                         FROM matches m LEFT JOIN match_pr_overrides pr ON pr.match_id = m.id",
                        [],
                        |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, String>(2)?,
                                row.get::<_, Option<f64>>(3)?,
                            ))
                        },
                    )?;
                    assert_eq!(
                        match_row,
                        (
                            "White".into(),
                            "Winter Open".into(),
                            "2026-01-03".into(),
                            None
                        )
                    );
                }
                let row = db.query_row(
                    "SELECT c.review_count, f.front, f.back, n.tags, l.audio
                 FROM learning_cards c JOIN anki_card_faces f ON c.id = f.card_id
                 LEFT JOIN anki_card_notes l ON c.id = l.card_id
                 LEFT JOIN anki_notes n ON n.package = l.package AND n.guid = l.guid",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, Option<String>>(3)?,
                            r.get::<_, Option<String>>(4)?,
                        ))
                    },
                )?;
                assert_eq!(
                    row,
                    (
                        7,
                        "Q".into(),
                        "A".into(),
                        has_source.then(|| " original ".into()),
                        None
                    )
                );
                Ok(())
            })
            .await?;
        upgraded.close().await?;
    }
    Ok(())
}

/// SQLite finds the children of a deleted or changed row by the foreign key
/// alone. Without an index that leads with the key and whose condition is at
/// most `key IS NOT NULL`, each parent row scans the whole child table:
/// deleting a match of 5,735 positions then took 40 s.
#[tokio::test]
async fn a_library_with_missing_schema_objects_is_refused() -> Result<()> {
    let fixture = fixture();
    open(fixture.path.clone()).await?.close().await?;
    // Libraries created before the browse port lack its views.
    rusqlite::Connection::open(&fixture.path)?
        .execute_batch("DROP VIEW effective_analysis_selections")?;
    let error = Library::open(fixture.path.clone())
        .await
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains("view effective_analysis_selections is missing"),
        "{error}"
    );
    Ok(())
}

#[tokio::test]
async fn every_foreign_key_leads_an_index_its_lookups_can_use() -> Result<()> {
    let fixture = fixture();
    let library = open(fixture.path.clone()).await?;
    let unindexed = library
        .read(|db| -> Result<Vec<String>> {
            let tables: Vec<String> = db
                .prepare(
                    "SELECT name FROM sqlite_schema
                     WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\'",
                )?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let mut unindexed = Vec::new();
            for table in tables {
                let mut keys: Vec<(i64, Vec<String>)> = Vec::new();
                for key in db
                    .prepare("SELECT id, \"from\" FROM pragma_foreign_key_list(?1) ORDER BY id, seq")?
                    .query_map([&table], |row| Ok((row.get(0)?, row.get(1)?)))?
                {
                    let (id, column): (i64, String) = key?;
                    match keys.last_mut() {
                        Some((last, columns)) if *last == id => columns.push(column),
                        _ => keys.push((id, vec![column])),
                    }
                }
                let indexes: Vec<(Vec<String>, String)> = db
                    .prepare(
                        "SELECT l.name, coalesce(s.sql, '') FROM pragma_index_list(?1) l
                         LEFT JOIN sqlite_schema s ON s.type = 'index' AND s.name = l.name",
                    )?
                    .query_map([&table], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))?
                    .map(|index| {
                        let (name, sql) = index?;
                        let columns = db
                            .prepare("SELECT coalesce(name, '') FROM pragma_index_info(?1) ORDER BY seqno")?
                            .query_map([&name], |row| row.get(0))?
                            .collect::<rusqlite::Result<_>>()?;
                        Ok((columns, sql))
                    })
                    .collect::<Result<_>>()?;
                for (_, columns) in keys {
                    let usable = indexes.iter().any(|(leading, sql)| {
                        leading.starts_with(&columns)
                            && sql.split_once(" WHERE ").is_none_or(|(_, condition)| {
                                condition.trim_end_matches(';')
                                    == format!("{} IS NOT NULL", columns[0])
                            })
                    });
                    // The singleton row of `configuration_state` needs none.
                    if !usable && table != "configuration_state" {
                        unindexed.push(format!("{table} ({})", columns.join(", ")));
                    }
                }
            }
            Ok(unindexed)
        })
        .await?;
    assert_eq!(unindexed, Vec::<String>::new());
    library.close().await
}

#[tokio::test]
async fn one_owner_holds_a_library_until_it_closes_it() -> Result<()> {
    let fixture = fixture();
    let owner = Library::open(fixture.path.clone()).await?;
    let counted = owner
        .store()
        .read(|db| -> Result<i64> {
            Ok(db.query_row("SELECT count(*) FROM databases", [], |row| row.get(0))?)
        })
        .await?;
    assert_eq!(counted, 6);

    // The same file under another spelling of its path is still the same library.
    let folder = fixture.path.parent().unwrap();
    let respelled = folder.join(".").join(fixture.path.file_name().unwrap());
    for path in [fixture.path.clone(), respelled] {
        let refused = Library::open(path).await.err().expect("a second owner");
        assert!(refused.to_string().contains("already open"), "{refused:#}");
        assert_eq!(
            refused.downcast_ref(),
            Some(&super::OpenError::AlreadyOpen {
                path: fixture.path.canonicalize()?
            })
        );
    }
    // A refused owner must not have closed or unlocked the library.
    owner
        .store()
        .write(|tx| -> Result<usize> {
            Ok(tx.execute("UPDATE counters SET value = value + 1", [])?)
        })
        .await?;

    owner.close().await?;
    let next = Library::open(fixture.path.clone()).await?;
    next.close().await?;

    // A clone that outlives `close` keeps neither the store nor the lock.
    let dropped = Library::open(fixture.path.clone()).await?;
    drop(dropped.clone());
    drop(dropped);
    Library::open(fixture.path.clone()).await?.close().await
}

/// Child processes started on other threads briefly share every open file
/// description. A closed library must still reopen at once while engines
/// start.
#[tokio::test(flavor = "multi_thread")]
async fn a_closed_library_reopens_while_other_threads_start_processes() -> Result<()> {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let fixture = fixture();
    let stop = Arc::new(AtomicBool::new(false));
    let spawners = (0..4)
        .map(|_| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let _ = std::process::Command::new("/usr/bin/true").status();
                }
            })
        })
        .collect::<Vec<_>>();
    let mut reopened = Ok(());
    for _ in 0..100 {
        reopened = match Library::open(fixture.path.clone()).await {
            Ok(library) => library.close().await,
            Err(error) => Err(error),
        };
        if reopened.is_err() {
            break;
        }
    }
    stop.store(true, Ordering::Relaxed);
    for spawner in spawners {
        spawner.join().expect("process spawner panicked");
    }
    reopened
}

const LOCK_PROBE: &str = "NEONDOJO_TEST_MAIN_LIBRARY_LOCK_PROBE";

/// Runs in a child process of `another_process_cannot_open_an_open_library`.
#[tokio::test]
#[ignore = "helper process for another_process_cannot_open_an_open_library"]
async fn lock_probe() -> Result<()> {
    match std::env::var_os(LOCK_PROBE) {
        Some(path) => Library::open(PathBuf::from(path)).await?.close().await,
        None => Ok(()),
    }
}

#[tokio::test]
async fn another_process_cannot_open_an_open_library() -> Result<()> {
    let fixture = fixture();
    let module = module_path!().split_once("::").map_or("", |(_, path)| path);
    let probe = || -> Result<bool> {
        Ok(std::process::Command::new(std::env::current_exe()?)
            .args(["--exact", &format!("{module}::lock_probe"), "--ignored"])
            .env(LOCK_PROBE, &fixture.path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?
            .success())
    };
    let owner = Library::open(fixture.path.clone()).await?;
    assert!(!probe()?, "another process opened a library this one holds");
    owner.close().await?;
    assert!(probe()?, "another process could not open a closed library");
    Ok(())
}

#[tokio::test]
async fn a_library_needs_an_existing_folder_and_a_file_name() {
    let fixture = fixture();
    let folder = fixture.path.parent().unwrap();
    let missing = folder.join("missing").join("library.sqlite3");
    let refused = Library::open(missing.clone()).await.err().unwrap();
    assert_eq!(
        refused.downcast_ref::<super::OpenError>(),
        Some(&super::OpenError::Missing {
            path: missing.clone()
        })
    );
    assert!(!missing.exists());
    assert!(Library::open(folder.join("..")).await.is_err());
}

#[tokio::test]
async fn generated_columns_and_checks_follow_the_schema_functions() -> Result<()> {
    let fixture = fixture();
    let library = open(fixture.path.clone()).await?;
    let (match_uuid, position) = (Uuid::new_v4(), Uuid::new_v4());
    let mut points = [0; 26];
    points[6] = 2;
    points[19] = -3;
    library
        .write(move |tx| -> Result<()> {
            let now = tx.now().timestamp_micros();
            tx.execute(
                "INSERT INTO matches (id, filename, format, sha256, white, black, match_length,
                     position_count, original, sgf, created_at, match_no, played_on)
                 VALUES (?1, 'Finale.SGF', 'sgf', 'abc', 'MÜLLER', 'Zoë', 7, 1, x'00', '(;)', ?2, 1,
                     '2014-08-03')",
                (Id(match_uuid), now),
            )?;
            tx.execute(
                "INSERT INTO positions (id, match_uuid, ordinal, game_no, ply, player, die1, die2,
                     board, position_id, gnubg_match_id, notation)
                 VALUES (?1, ?2, 0, 1, 0, 0, 3, 1, ?3, 'position', ?4, '')",
                (
                    Id(position),
                    Id(match_uuid),
                    Board::from_points(&points).unwrap(),
                    match_id(7, [3, 5], 2, 1, false, false, 0, [3, 1]),
                ),
            )?;
            Ok(())
        })
        .await?;
    let (search_text, context, pips) = library
        .read(|db| -> Result<_> {
            Ok((
                db.query_row("SELECT search_text FROM matches", [], |row| {
                    row.get::<_, String>(0)
                })?,
                db.query_row(
                    "SELECT source_white_score, source_black_score, source_crawford,
                            source_cube_value, source_cube_owner FROM positions",
                    [],
                    |row| <(i64, i64, i64, i64, i64)>::try_from(row),
                )?,
                db.query_row(
                    "SELECT nd_checker_pips(board, 0), nd_checker_pips(board, 1) FROM positions",
                    [],
                    |row| <(i64, i64)>::try_from(row),
                )?,
            ))
        })
        .await?;
    assert_eq!(search_text, "müller zoë finale.sgf");
    assert_eq!(context, (3, 5, 0, 2, 1));
    assert_eq!(pips, (12, 18));

    // An impossible calendar date, an oversized board and a dangling
    // reference are each refused.
    for statement in [
        "UPDATE matches SET played_on = '2014-02-30'",
        "UPDATE matches SET played_on = '3 August 2014'",
        "UPDATE positions SET board = zeroblob(25)",
        "UPDATE positions SET match_uuid = zeroblob(16)",
        "UPDATE matches SET import_warnings = '{}'",
    ] {
        let refused = library
            .write(move |tx| -> Result<usize> { Ok(tx.execute(statement, [])?) })
            .await;
        assert!(refused.is_err(), "{statement}");
    }
    library.close().await
}

#[test]
fn match_context_reads_scores_crawford_and_cube() {
    assert_eq!(
        match_context(&match_id(7, [3, 5], 2, 1, false, false, 0, [3, 1])),
        Some([3, 5, 0, 2, 1])
    );
    // Centered cube, Crawford game, the other player on roll.
    assert_eq!(
        match_context(&match_id(5, [4, 2], 1, 3, true, false, 1, [6, 6])),
        Some([4, 2, 1, 1, -1])
    );
    assert_eq!(
        match_context(&match_id(0, [0, 0], 64, 0, false, true, 1, [2, 5])),
        Some([0, 0, 0, 64, 0])
    );
    // Without rolled dice there is no checker decision to browse.
    assert_eq!(
        match_context(&match_id(7, [0, 1], 2, 0, false, false, 0, [0, 0])),
        None
    );
    for junk in [
        "",
        "synthetic",
        "cAkAAAAAAAA",
        "cAkAAAAAAAAAA",
        "cAkA AAAAAAA",
        "cAkAAAAAAA==",
    ] {
        assert_eq!(match_context(junk), None, "{junk:?}");
    }
}

#[test]
fn checker_pips_counts_each_side_from_its_own_end() {
    let board = |points: [i32; 26]| -> Vec<u8> {
        let board = Board::from_points(&points).unwrap();
        board.0.iter().map(|count| *count as u8).collect()
    };
    let mut points = [0; 26];
    assert_eq!(checker_pips(&board(points), 0), 0);
    points[6] = 5;
    points[25] = 1;
    points[1] = -2;
    points[0] = -1;
    // 5 * 6 + 25 for the side with positive entries.
    assert_eq!(checker_pips(&board(points), 0), 55);
    // 2 * 24 + 25 for the other side.
    assert_eq!(checker_pips(&board(points), 1), 73);
}

/// Imported analyses with and without usable values.
fn analysis_documents() -> Vec<(serde_json::Value, bool)> {
    let placeholder = json!({
        "engine": "Unknown", "method": "unknown", "depth": null,
        "raw": {
            "analysis_id": "b86cd1b0-4d12-80e6-86ba-511a59c022f0",
            "currency": null, "best_equity": 0, "equity_loss": 0.0
        }
    });
    let mut analysed = placeholder.clone();
    analysed["raw"]["best_equity"] = json!(0.25);
    let mut other_engine = placeholder.clone();
    other_engine["engine"] = json!("XG");
    vec![
        (
            json!({"candidates": [{"move": "24/20"}, {"equity": -0.125}]}),
            true,
        ),
        (
            json!({"candidates": [{"equity": "0.5"}, {"equity": null}]}),
            false,
        ),
        (
            json!({"candidates": [{"probabilities": {"win": 0.5}}]}),
            true,
        ),
        (
            json!({"candidates": [{"probabilities": {"win": null}}]}),
            false,
        ),
        (json!({"candidates": {"equity": 1}}), true),
        (json!({"candidates": [[{"equity": 1}]]}), true),
        (json!({"candidates": [{"equity": [0.5]}]}), true),
        (json!({"candidates": [{"equity": [[0.5]]}]}), false),
        (json!({"raw": {"best_equity": 0}}), true),
        (json!({"raw": {"equity_loss": 0}}), true),
        (json!({"raw": {"equity_loss": -0.01}}), false),
        (json!({"raw": [{"equity_loss": 0.01}]}), true),
        (json!({"cube": {"no_double": 0.1}}), true),
        (json!({"cube": {"double_take": -0.2}}), true),
        (json!({"cube": {"double_pass": 1}}), true),
        (json!({"cube": {"cubeful_take_value": 0}}), true),
        (json!({"cube": {"equity_loss": -1}}), false),
        (json!({"cube": {"probabilities": {"gammon": 0.1}}}), true),
        (json!({"cube": {"probabilities": [{"gammon": 0.1}]}}), true),
        (json!({"cube": {"probabilities": {"all": [0.1]}}}), true),
        (
            json!({"cube": {"source": {"a": {"b": [null, {"c": 3}]}}}}),
            true,
        ),
        (json!({"cube": {"source": 3}}), true),
        (json!({"cube": {"source": {"a": "3", "b": [true]}}}), false),
        (json!({"cube": {"take": 0.5}, "note": 1}), false),
        (json!([{"raw": {"best_equity": 1}}]), true),
        (json!({}), false),
        (json!(null), false),
        (json!(1), false),
        (placeholder, false),
        (analysed, true),
        (other_engine, true),
    ]
}

#[test]
fn analysis_has_values_needs_a_number_in_a_known_place() {
    for (document, expected) in analysis_documents() {
        assert_eq!(analysis_has_values(&document), expected, "{document}");
    }
}

/// How a ported write publishes: it clones the state into a post-commit hook.
/// Subscribers hear about a change once it is committed, and never about one
/// that was rolled back.
#[tokio::test]
async fn notifications_leave_a_library_only_after_the_commit() -> Result<()> {
    use super::test_support::{MISSING_GNUBG, OnLibrary};
    use crate::job_events::{JobEventKind, JobNotification};

    let on_library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let state = on_library.facade.state().clone();
    let library = state.library().clone();
    let mut jobs = state.subscribe_job_updates();
    let restores = state.subscribe_database_restores();
    let job = Uuid::new_v4();
    const BUMP: &str = "UPDATE counters SET value = value + 1 WHERE name = 'matches.match_no'";
    let counter = |db: &rusqlite::Connection| -> Result<i64> {
        Ok(db.query_row(
            "SELECT value FROM counters WHERE name = 'matches.match_no'",
            [],
            |row| row.get(0),
        )?)
    };

    let publisher = state.clone();
    let rolled_back = library
        .write(move |tx| -> Result<()> {
            tx.execute(BUMP, [])?;
            tx.after_commit(move || publisher.notify_job_status(job));
            anyhow::bail!("the write fails after it registered its notification")
        })
        .await;
    assert!(rolled_back.is_err());
    assert!(jobs.try_recv().is_err());
    assert_eq!(library.read(counter).await?, 0);

    let publisher = state.clone();
    library
        .write(move |tx| -> Result<()> {
            tx.execute(BUMP, [])?;
            tx.after_commit(move || {
                publisher.notify_job_progress(job);
                publisher.notify_database_restored();
            });
            Ok(())
        })
        .await?;
    // Whoever is woken reads the committed change.
    assert_eq!(
        jobs.try_recv()?,
        Some(JobNotification {
            job_id: job,
            kind: JobEventKind::Progress
        })
    );
    assert_eq!(library.read(counter).await?, 1);
    assert_eq!(
        jobs.try_recv()?,
        None,
        "a restore asks every stream to recheck"
    );
    assert!(restores.has_changed()?);
    on_library.close().await;
    Ok(())
}

#[tokio::test]
async fn upgrading_v20_preserves_settings_and_accepts_both_tachiai_modes() -> Result<()> {
    use crate::sqlite_store::{Schema, Store};
    static V20: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(20).0,
        ..super::SCHEMA
    };
    let fixture = fixture();
    let old = Store::open(fixture.path.clone(), &V20).await?;
    old.write(|tx| -> Result<()> {
        tx.execute_batch("INSERT INTO app_settings (singleton, version, gnubg_path, play_engine, play_plies) VALUES (1, 17, '/opt/gnubg', 'tachiai', 4)")?;
        Ok(())
    }).await?;
    old.close().await?;
    let library = open(fixture.path.clone()).await?;
    let accepted = library
        .write(|tx| -> Result<Vec<bool>> {
            assert!(tx.query_row("SELECT version=17 AND gnubg_path='/opt/gnubg' AND play_engine='tachiai' AND play_plies=4 FROM app_settings", [], |row| row.get::<_,bool>(0))?);
            tx.execute_batch("UPDATE app_settings SET analysis_engine='tachiai_enhanced', analysis_plies=3")?;
            assert!(tx.execute_batch("UPDATE app_settings SET analysis_plies=5").is_err());
            let set = |engine: &str, plies: i32| {
                tx.execute(
                    "UPDATE app_settings SET play_engine = ?1, play_plies = ?2",
                    rusqlite::params![engine, plies],
                )
                .is_ok()
            };
            Ok(vec![
                set("tachiai_enhanced", 4),
                set("tachiai_enhanced", 5),
                set("tachiai", 4),
                set("tachiai", 1),
                set("tachiai", 5),
                set("tachiai", 0),
                set("gnubg", 4),
                set("bgsage", 3),
            ])
        })
        .await?;
    assert_eq!(
        accepted,
        [true, false, true, true, false, false, false, false]
    );
    library.close().await
}

#[tokio::test]
async fn settings_accept_puretd_at_its_analysis_depths() -> Result<()> {
    let fixture = fixture();
    let library = open(fixture.path.clone()).await?;
    let accepted = library
        .write(|tx| -> Result<Vec<bool>> {
            tx.execute(
                "INSERT INTO app_settings (singleton, gnubg_path) VALUES (1, '/opt/gnubg')",
                [],
            )?;
            let set_analysis = |engine: &str, plies: i32| {
                tx.execute(
                    "UPDATE app_settings SET analysis_engine = ?1, analysis_plies = ?2",
                    rusqlite::params![engine, plies],
                )
                .is_ok()
            };
            let set_play = |engine: &str, plies: i32| {
                tx.execute(
                    "UPDATE app_settings SET play_engine = ?1, play_plies = ?2",
                    rusqlite::params![engine, plies],
                )
                .is_ok()
            };
            Ok(vec![
                set_analysis("puretd", 1),
                set_analysis("puretd", 2),
                set_analysis("puretd", 3),
                set_analysis("puretd", 4),
                set_analysis("puretd", 5),
                set_analysis("puretd", 0),
                set_play("puretd", 1),
                set_play("puretd", 2),
                set_play("puretd", 3),
                set_play("puretd", 4),
                set_play("puretd", 0),
            ])
        })
        .await?;
    assert_eq!(
        accepted,
        [
            true, true, true, true, false, false, true, true, true, false, false
        ]
    );
    library.close().await
}

#[tokio::test]
async fn upgrading_v13_keeps_existing_players_and_leaves_profile_details_empty() -> Result<()> {
    use crate::sqlite_store::{Schema, Store, codec::Id};

    static V13: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(13).0,
        ..super::SCHEMA
    };
    let fixture = fixture();
    let id = Uuid::new_v4();
    let previous = Store::open(fixture.path.clone(), &V13).await?;
    previous
        .write(move |tx| -> Result<()> {
            tx.execute(
                "INSERT INTO player_profiles (id, source_name, first_name, version)
                 VALUES (?1, 'Original Name', 'Original', 7)",
                [Id(id)],
            )?;
            Ok(())
        })
        .await?;
    previous.close().await?;

    let library = Library::open_existing(fixture.path.clone()).await?;
    library
        .store()
        .read(move |db| -> Result<()> {
            let (name, version, defaults): (String, i64, bool) = db.query_row(
                "SELECT first_name, version, country_code IS NULL AND birth_year IS NULL
                     AND profile_pr IS NULL AND comment = '' AND tags = '[]'
                 FROM player_profiles WHERE id = ?1",
                [Id(id)],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            assert_eq!((name.as_str(), version, defaults), ("Original", 7, true));
            Ok(())
        })
        .await?;
    library.close().await
}

#[tokio::test]
async fn upgrading_v17_keeps_matches_and_starts_with_an_empty_review_queue() -> Result<()> {
    use crate::sqlite_store::{Schema, Store};
    static V17: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(17).0,
        ..super::SCHEMA
    };
    let fixture = fixture();
    let old = Store::open(fixture.path.clone(), &V17).await?;
    old.write(|tx| -> Result<()> {
        tx.execute_batch("INSERT INTO matches
            (id,filename,format,sha256,white,black,match_length,position_count,created_at,match_no,original,sgf)
            VALUES(zeroblob(16),'old.sgf','sgf','old','A','B',7,0,1,1,x'','')")?;
        Ok(())
    }).await?;
    old.close().await?;
    let upgraded = open(fixture.path.clone()).await?;
    upgraded.read(|db| -> Result<()> {
        let counts: (i64,i64) = db.query_row("SELECT count(*), count(r.state) FROM matches m LEFT JOIN match_review_states r ON r.match_id=m.id", [], |r| Ok((r.get(0)?,r.get(1)?)))?;
        assert_eq!(counts, (1,0));
        Ok(())
    }).await?;
    upgraded.close().await
}

#[tokio::test]
async fn upgrading_v18_pins_only_pending_assessment_instructions() -> Result<()> {
    use crate::sqlite_store::{Schema, Store};
    static V18: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(18).0,
        ..super::SCHEMA
    };
    let fixture = fixture();
    let old = Store::open(fixture.path.clone(), &V18).await?;
    old.write(|tx| -> Result<()> {
        tx.execute_batch(
            "INSERT INTO match_assessments
            (id,report_id,report_version,language,prompt_version,model,status,result,created_at)
            VALUES(zeroblob(16),zeroblob(16),1,'en',1,'model','queued',NULL,1),
                  (randomblob(16),zeroblob(16),1,'de',1,'model','completed','{}',2)",
        )?;
        Ok(())
    })
    .await?;
    old.close().await?;
    let upgraded = open(fixture.path.clone()).await?;
    upgraded.read(|db| -> Result<()> {
        let prompt: String = db.query_row("SELECT prompt_text FROM match_assessments WHERE status='queued'", [], |row| row.get(0))?;
        assert_eq!(prompt, include_str!("../match_assessment/prompt.txt"));
        let saved: String = db.query_row("SELECT result FROM match_assessments WHERE status='completed' AND prompt_text IS NULL", [], |row| row.get(0))?;
        assert_eq!(saved, "{}");
        Ok(())
    }).await?;
    upgraded.close().await
}

#[tokio::test]
async fn upgrading_v19_keeps_assessments_and_pending_instructions_without_guessing_names()
-> Result<()> {
    use crate::sqlite_store::{Schema, Store};
    static V19: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(19).0,
        ..super::SCHEMA
    };
    let fixture = fixture();
    let old = Store::open(fixture.path.clone(), &V19).await?;
    old.write(|tx| -> Result<()> {
        tx.execute_batch(
            "INSERT INTO match_assessments
             (id,report_id,report_version,language,prompt_version,model,status,result,created_at,prompt_text)
             VALUES(zeroblob(16),zeroblob(16),1,'en',1,'model','completed','{}',1,NULL),
                   (randomblob(16),zeroblob(16),1,'de',1,'model','queued',NULL,2,'Custom prompt')",
        )?;
        Ok(())
    }).await?;
    old.close().await?;
    let upgraded = open(fixture.path.clone()).await?;
    upgraded.write(|tx| -> Result<()> {
        tx.execute_batch(
            "INSERT INTO match_assessments
             (id,report_id,report_version,language,prompt_version,model,status,created_at,prompt_id,prompt_name,prompt_text)
             VALUES(randomblob(16),zeroblob(16),1,'en',1,'model','queued',3,randomblob(16),'New','New prompt')",
        )?;
        let count: i64 = tx.query_row(
            "SELECT count(*) FROM match_assessments
             WHERE prompt_id = zeroblob(16) AND prompt_name IS NULL
               AND ((status = 'completed' AND result = '{}' AND id = zeroblob(16))
                 OR (status = 'queued' AND prompt_text = 'Custom prompt'))",
            [], |r| r.get(0))?;
        assert_eq!(count, 2);
        Ok(())
    }).await?;
    upgraded.close().await
}

#[tokio::test]
async fn selector_inspection_does_not_upgrade_and_needs_matching_consent() -> Result<()> {
    use crate::sqlite_store::{Schema, Store};
    static V20: Schema = Schema {
        steps: super::SCHEMA.steps.split_at(20).0,
        ..super::SCHEMA
    };
    let fixture = fixture();
    let path = fixture.path;
    Store::open(path.clone(), &V20).await?.close().await?;
    let before = std::fs::read(&path)?;
    let preview = Library::inspect(path.clone()).await?;
    assert_eq!(preview.version, 20);
    assert_eq!(preview.owner, None);
    assert!(!path.with_extension("sqlite3.lock").exists());
    for consent in [None, Some(19)] {
        let error = Library::open_selected(path.clone(), consent)
            .await
            .err()
            .unwrap();
        assert!(matches!(
            error.downcast_ref(),
            Some(super::OpenError::UpgradeRequired { found: 20, .. })
        ));
        assert_eq!(std::fs::read(&path)?, before);
    }
    let copy = path.with_file_name("test-copy.sqlite3");
    Library::copy_for_open(path.clone(), copy.clone()).await?;
    assert!(
        Library::copy_for_open(path.clone(), copy.clone())
            .await
            .is_err()
    );
    let active = Library::open_selected(copy.clone(), Some(20)).await?;
    let preview = Library::inspect(copy.clone()).await?;
    assert_eq!(preview.version, Library::schema_version());
    assert_eq!(preview.owner, Some(std::process::id()));
    assert_eq!(std::fs::read(&path)?, before);
    active.close().await?;
    assert_eq!(Library::inspect(copy).await?.owner, None);
    Ok(())
}

#[tokio::test]
async fn selector_copy_reads_the_active_generation_and_its_live_wal() -> Result<()> {
    use super::backup;
    let fixture = fixture();
    let root = fixture.path;
    Library::create_new(root.clone()).await?.close().await?;
    let folder = backup::sibling(&root, ".generations").join(Uuid::new_v4().to_string());
    std::fs::create_dir_all(&folder)?;
    let active = folder.join("library.sqlite3");
    Library::create_new(active.clone()).await?.close().await?;
    backup::publish_selection(&root, &active, &root, &folder)?;
    let library = Library::open_selected(root.clone(), None).await?;
    library
        .store()
        .write(|tx| -> Result<()> {
            tx.execute(
                "INSERT INTO app_settings(singleton, version, gnubg_path) VALUES (1, 41, 'test')",
                [],
            )?;
            Ok(())
        })
        .await?;
    assert_eq!(
        Library::inspect(root.clone()).await?.owner,
        Some(std::process::id())
    );
    assert!(
        Library::copy_for_open(root.clone(), folder.join("new.sqlite3"))
            .await
            .is_err()
    );
    let copy = root.with_file_name("test-copy.sqlite3");
    Library::copy_for_open(root.clone(), copy.clone()).await?;
    let copied = Library::open_selected(copy, None).await?;
    let version = copied
        .store()
        .read(|db| -> Result<i32> {
            Ok(db.query_row(
                "SELECT version FROM app_settings WHERE singleton=1",
                [],
                |row| row.get(0),
            )?)
        })
        .await?;
    assert_eq!(version, 41);
    copied.close().await?;
    assert!(Library::open_existing(root).await.is_err());
    library.close().await
}

#[tokio::test]
async fn selector_refuses_newer_foreign_and_missing_files_without_replacing_them() -> Result<()> {
    use super::OpenError;
    let fixture = fixture();
    let path = fixture.path;
    let error = Library::inspect(path.clone()).await.unwrap_err();
    assert!(matches!(
        error.downcast_ref(),
        Some(OpenError::Missing { .. })
    ));
    assert!(!path.exists());
    std::fs::write(&path, "other file")?;
    let error = Library::inspect(path.clone()).await.unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&OpenError::NotALibrary));
    assert_eq!(std::fs::read(&path)?, b"other file");
    let newer = path.with_file_name("newer.sqlite3");
    let db = rusqlite::Connection::open(&newer)?;
    db.pragma_update(None, "application_id", super::APPLICATION_ID)?;
    db.pragma_update(None, "user_version", Library::schema_version() + 1)?;
    drop(db);
    let error = Library::inspect(newer).await.unwrap_err();
    assert!(matches!(
        error.downcast_ref(),
        Some(OpenError::Newer { .. })
    ));
    Ok(())
}
