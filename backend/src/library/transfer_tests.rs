use super::*;
use crate::{
    backgammon::ids::match_id,
    library::{
        self,
        functions::{checker_pips, match_context},
        tests::analysis_documents,
    },
    sqlite_store::codec::{Id, Micros},
    store,
};
use serde_json::json;

const WC2014: &str = include_str!("../../tests/fixtures/WC2014.gnubg.sgf");

struct Fixture {
    directory: tempfile::TempDir,
    path: PathBuf,
}

fn fixture() -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("library.sqlite3");
    Fixture { directory, path }
}

impl Fixture {
    fn files(&self) -> Vec<String> {
        let mut files: Vec<String> = fs::read_dir(self.directory.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        files
    }
}

/// A direct connection to a library file, with the schema functions.
fn connect(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    (SCHEMA.functions)(&db)?;
    Ok(db)
}

/// Each row of `sql` as one text.
fn lines(db: &Connection, sql: &str) -> Result<Vec<String>> {
    let mut statement = db.prepare(sql)?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// xorshift64, so the parity cases are the same on every run.
fn sequence(mut state: u64) -> impl FnMut() -> u64 {
    move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    }
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn the_sqlite_schema_matches_the_postgresql_catalog(pool: PgPool) -> Result<()> {
    let fixture = fixture();
    library::open(fixture.path.clone()).await?.close().await?;
    let mut source = pool.acquire().await?;
    let tables = plan(
        &source_columns(&mut source).await?,
        &target_schema(&connect(&fixture.path)?)?,
    )?;
    assert_eq!(tables.len(), 63);
    let sequences: Vec<(String, bool)> = tables
        .iter()
        .flat_map(|table| {
            let name = |sequence: &Sequence| format!("{}.{}", table.name, sequence.column);
            table
                .sequences
                .iter()
                .map(move |sequence| (name(sequence), sequence.autoincrement))
        })
        .collect();
    assert_eq!(
        sequences,
        [
            ("benchmark_runs.queue_no".to_owned(), false),
            ("job_events.id".to_owned(), true),
            ("matches.match_no".to_owned(), false),
            ("move_analyses.id".to_owned(), true),
        ]
    );
    let generated: Vec<String> = tables
        .iter()
        .flat_map(|table| {
            table
                .generated
                .iter()
                .map(move |column| format!("{}.{}", table.name, column.name))
        })
        .collect();
    assert_eq!(
        generated,
        [
            "annotations.target_kind",
            "annotations.target_id",
            "databases.is_system",
            "matches.search_text",
            "positions.source_white_score",
            "positions.source_black_score",
            "positions.source_crawford",
            "positions.source_cube_value",
            "positions.source_cube_owner",
        ]
    );
    Ok(())
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn the_schema_functions_match_their_postgresql_originals(pool: PgPool) -> Result<()> {
    let mut next = sequence(0x9e37_79b9_7f4a_7c15);

    // Match IDs: every field combination the browser reads, then arbitrary
    // bit patterns and text that is no Match ID at all.
    let mut ids = Vec::new();
    for (length, scores) in [(0, [0, 0]), (7, [3, 5]), (25, [24, 0]), (5, [4, 2])] {
        for cube in [1, 2, 64, 32_768] {
            for owner in 0..4 {
                for dice in [[0, 0], [3, 1], [6, 6]] {
                    let crawford = cube == 1 && owner == 3;
                    let player = (cube + owner) % 2;
                    ids.push(match_id(
                        length, scores, cube, owner, crawford, false, player, dice,
                    ));
                }
            }
        }
    }
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for _ in 0..4_000 {
        let text: Vec<u8> = (0..12).map(|_| ALPHABET[(next() % 64) as usize]).collect();
        ids.push(String::from_utf8(text)?);
    }
    for junk in [
        "",
        "synthetic",
        "cAkAAAAAAAA",
        "cAkAAAAAAAAAA",
        "cAkA AAAAAAA",
        "cAkAAAAAAA==",
    ] {
        ids.push(junk.to_owned());
    }
    let original: Vec<Option<Vec<i32>>> = sqlx::query_scalar(
        "SELECT public.position_browser_context(t.id)
         FROM unnest($1::text[]) WITH ORDINALITY AS t(id, n) ORDER BY t.n",
    )
    .bind(&ids)
    .fetch_all(&pool)
    .await?;
    assert!(original.iter().filter(|context| context.is_some()).count() > 100);
    for (id, original) in ids.iter().zip(original) {
        let ported = match_context(id).map(|context| context.map(|entry| entry as i32).to_vec());
        assert_eq!(ported, original, "{id:?}");
    }

    // Pip counts of arbitrary boards for both sides.
    let boards: Vec<(Vec<i32>, i32)> = (0..500)
        .map(|n| {
            let board = (0..26).map(|_| (next() % 31) as i32 - 15).collect();
            (board, n % 2)
        })
        .collect();
    let cases: Vec<serde_json::Value> = boards
        .iter()
        .map(|(board, side)| json!({"board": board, "side": side}))
        .collect();
    let original: Vec<i32> = sqlx::query_scalar(
        "SELECT public.checker_pips(
             ARRAY(SELECT e.point::int
                   FROM jsonb_array_elements_text(t.item -> 'board') WITH ORDINALITY AS e(point, i)
                   ORDER BY e.i),
             (t.item ->> 'side')::int)
         FROM jsonb_array_elements($1) WITH ORDINALITY AS t(item, n) ORDER BY t.n",
    )
    .bind(json!(cases))
    .fetch_all(&pool)
    .await?;
    for ((board, side), original) in boards.iter().zip(original) {
        let stored: Vec<u8> = board.iter().map(|count| *count as i8 as u8).collect();
        assert_eq!(
            checker_pips(&stored, (*side).into()),
            i64::from(original),
            "{board:?}"
        );
    }

    // Imported analyses with and without values.
    let documents = analysis_documents();
    let original: Vec<bool> = sqlx::query_scalar(
        "SELECT public.imported_analysis_has_values(t.item)
         FROM jsonb_array_elements($1) WITH ORDINALITY AS t(item, n) ORDER BY t.n",
    )
    .bind(json!(
        documents
            .iter()
            .map(|(document, _)| document)
            .collect::<Vec<_>>()
    ))
    .fetch_all(&pool)
    .await?;
    for ((document, expected), original) in documents.iter().zip(original) {
        assert_eq!(original, *expected, "{document}");
    }
    Ok(())
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn a_new_library_starts_with_the_rows_of_a_new_postgresql_database(
    pool: PgPool,
) -> Result<()> {
    let (created, transferred) = (fixture(), fixture());
    library::open(created.path.clone()).await?.close().await?;
    let report = transfer(&pool, &transferred.path, |_| {}).await?;
    assert_eq!(report.tables.len(), 63);
    assert_eq!(report.tables.iter().map(|table| table.rows).sum::<u64>(), 9);

    let (created, transferred) = (connect(&created.path)?, connect(&transferred.path)?);
    for rows in [
        "SELECT concat_ws('|', hex(id), name, description, version, is_default, collection_only,
                is_system) FROM databases ORDER BY id",
        "SELECT concat_ws('|', id, new_cards_per_day) FROM learning_preferences",
        "SELECT concat_ws('|', name, value) FROM counters ORDER BY name",
        "SELECT concat_ws('|', type, name, tbl_name, sql) FROM sqlite_schema ORDER BY type, name",
    ] {
        let expected = lines(&transferred, rows)?;
        assert!(!expected.is_empty(), "{rows}");
        assert_eq!(lines(&created, rows)?, expected, "{rows}");
    }
    Ok(())
}

/// One imported match with a note, a job with events, study cards and an
/// engine duel: every column encoding and both kinds of sequence.
async fn seed(pool: &PgPool) -> Result<Uuid> {
    let parsed = crate::import::parse_sgf(WC2014)?;
    let imported = store::import_match(
        pool,
        "WC2014.sgf",
        "sgf",
        WC2014.as_bytes(),
        WC2014,
        &parsed,
    )
    .await?;
    let match_uuid = imported.r#match.id;
    for statement in [
        "UPDATE matches SET played_on = '2014-08-03', tournament = 'Monte Carlo' WHERE id = $1",
        "INSERT INTO annotations (id, match_uuid, tags, comment, version)
         VALUES (gen_random_uuid(), $1, ARRAY['blunder', 'Rückspiel'], 'Zu früh gedoppelt', 1)",
        "INSERT INTO match_moves (match_uuid, game_no, move_no, kind, player, notation,
             position_uuid, board, dice, position_id, gnubg_match_id)
         SELECT match_uuid, game_no, 1, 'checker', player, notation, id, board, dice, position_id,
             gnubg_match_id
         FROM positions WHERE match_uuid = $1 ORDER BY ordinal LIMIT 1
         ON CONFLICT DO NOTHING",
        "INSERT INTO jobs (id, position_uuid, kind, plies, status, engine_config, engine_snapshot)
         SELECT '00000000-0000-0000-0000-0000000000aa', id, 'analysis', 1, 'queued', 'transfer-gnubg',
             '{\"engine_id\":\"gnubg\",\"gnubg_path\":\"/missing/gnubg\",\"engine_version\":null}'::jsonb
         FROM positions WHERE match_uuid = $1 ORDER BY ordinal LIMIT 1",
    ] {
        sqlx::query(statement)
            .bind(match_uuid)
            .execute(pool)
            .await?;
    }
    for statement in [
        "INSERT INTO job_events (job_id, event, data) VALUES
             ('00000000-0000-0000-0000-0000000000aa', 'progress', '{\"done\": 1, \"ratio\": 0.10}'),
             ('00000000-0000-0000-0000-0000000000aa', 'log', '[1e-7, 12345678901234567890]'),
             ('00000000-0000-0000-0000-0000000000aa', 'progress', '{}')",
        // The sequence has handed out 3; the highest stored id is 2.
        "DELETE FROM job_events WHERE id = (SELECT max(id) FROM job_events)",
        "INSERT INTO learning_cards (id, signature, payload, tags, stability, difficulty, last_review)
         VALUES
             (gen_random_uuid(), 'new', '{\"kind\": \"checker\"}', ARRAY['opening'], NULL, NULL, NULL),
             (gen_random_uuid(), 'seen', '{\"kind\": \"cube\"}', '{}', 2.5, 5.125, now())",
        "INSERT INTO engine_match_runs (id, configuration, engines, dice_version, total_matches)
         VALUES ('00000000-0000-0000-0000-0000000000bb', '{}', '[]', 'v1', 1)",
        "INSERT INTO engine_match_results (run_id, match_index, seed, score_a, score_b, games, sgf,
             outcomes)
         VALUES ('00000000-0000-0000-0000-0000000000bb', 0, gen_random_uuid(), 4, 1, 4, '(;)',
             ARRAY[2, 1, 0, 1, 0, 0])",
    ] {
        sqlx::query(statement).execute(pool).await?;
    }
    Ok(match_uuid)
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn a_library_arrives_complete_and_continues_its_sequences(pool: PgPool) -> Result<()> {
    let match_uuid = seed(&pool).await?;
    let fixture = fixture();
    let report = transfer(&pool, &fixture.path, |_| {}).await?;
    assert_eq!(fixture.files(), ["library.sqlite3"]);

    let positions: i64 = sqlx::query_scalar("SELECT count(*) FROM positions")
        .fetch_one(&pool)
        .await?;
    assert!(positions > 400);
    let rows = |name: &str| {
        let table = report.tables.iter().find(|table| table.name == name);
        table.map(|table| table.rows)
    };
    assert_eq!(report.tables.len(), 63);
    assert_eq!(rows("matches"), Some(1));
    assert_eq!(rows("positions"), Some(positions as u64));
    assert_eq!(rows("job_events"), Some(2));
    assert_eq!(rows("learning_cards"), Some(2));
    assert_eq!(
        report.counters,
        [
            ("benchmark_runs.queue_no".to_owned(), 0),
            ("job_events.id".to_owned(), 3),
            ("matches.match_no".to_owned(), 1),
            ("move_analyses.id".to_owned(), 0),
        ]
    );

    let library = library::open(fixture.path.clone()).await?;

    // The triggers set aside while the rows loaded are back.
    let triggers = library
        .read(|db| -> Result<Vec<String>> {
            Ok(db
                .prepare("SELECT name FROM sqlite_schema WHERE type = 'trigger' ORDER BY name")?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await?;
    assert_eq!(
        triggers,
        [
            "databases_protect_system_delete",
            "databases_protect_system_update"
        ]
    );

    // Identifiers, instants, dates, bytes and a generated column.
    let (created_at, played_on, original, search_text): (DateTime<Utc>, String, i32, String) =
        sqlx::query_as(
            "SELECT created_at, played_on::text, octet_length(original), search_text
             FROM matches WHERE id = $1",
        )
        .bind(match_uuid)
        .fetch_one(&pool)
        .await?;
    let stored = library
        .read(move |db| -> Result<_> {
            Ok(db.query_row(
                "SELECT created_at, played_on, length(original), search_text, match_no
                 FROM matches WHERE id = ?1",
                [Id(match_uuid)],
                |row| <(Micros, String, i32, String, i64)>::try_from(row),
            )?)
        })
        .await?;
    assert_eq!(
        stored,
        (Micros(created_at), played_on, original, search_text, 1)
    );
    assert_eq!(stored.1, "2014-08-03");

    // Boards, dice and the match context decoded by the schema function.
    type Position = (
        Uuid,
        Vec<i32>,
        Vec<i32>,
        Option<i32>,
        Option<i32>,
        Option<bool>,
    );
    let sample: Vec<Position> = sqlx::query_as(
        "SELECT id, board, dice, source_white_score, source_cube_value, source_crawford
         FROM positions ORDER BY ordinal",
    )
    .fetch_all(&pool)
    .await?;
    let stored = library
        .read(|db| -> Result<_> {
            let mut statement = db.prepare(
                "SELECT id, board, die1, die2, source_white_score, source_cube_value,
                        source_crawford
                 FROM positions ORDER BY ordinal",
            )?;
            let rows = statement.query_map([], |row| {
                let board: Board = row.get(1)?;
                Ok((
                    row.get::<_, Id>(0)?.0,
                    board.points(),
                    vec![row.get(2)?, row.get(3)?],
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            })?;
            Ok(rows.collect::<rusqlite::Result<Vec<Position>>>()?)
        })
        .await?;
    assert_eq!(stored, sample);
    assert!(sample.iter().any(|position| position.3.is_some()));

    // Arrays, JSON text and numbers.
    let texts = library
        .read(|db| -> Result<_> {
            Ok([
                lines(
                    db,
                    "SELECT concat_ws('|', tags, target_kind, search_text) FROM annotations",
                )?,
                lines(db, "SELECT data FROM job_events ORDER BY id")?,
                lines(
                    db,
                    "SELECT concat_ws('|', signature, tags, stability, difficulty,
                            last_review IS NULL) FROM learning_cards ORDER BY signature",
                )?,
                lines(db, "SELECT outcomes FROM engine_match_results")?,
                lines(
                    db,
                    "SELECT concat_ws('|', name, seq) FROM sqlite_sequence ORDER BY name",
                )?,
                lines(
                    db,
                    "SELECT concat_ws('|', name, value) FROM counters ORDER BY name",
                )?,
                lines(
                    db,
                    "SELECT concat_ws('|', count(*), sum(die1), sum(die2), sum(length(board)))
                     FROM match_moves",
                )?,
            ])
        })
        .await?;
    let annotation_search: String = sqlx::query_scalar("SELECT search_text FROM annotations")
        .fetch_one(&pool)
        .await?;
    let moves: String = sqlx::query_scalar(
        "SELECT concat_ws('|', count(*), sum(dice[1]), sum(dice[2]), sum(cardinality(board)))
         FROM match_moves",
    )
    .fetch_one(&pool)
    .await?;
    assert!(!moves.starts_with("0"));
    assert_eq!(
        texts,
        [
            vec![format!(
                "[\"blunder\",\"Rückspiel\"]|match|{annotation_search}"
            )],
            vec![
                "{\"done\": 1, \"ratio\": 0.10}".to_owned(),
                "[0.0000001, 12345678901234567890]".to_owned()
            ],
            vec![
                "new|[\"opening\"]|1".to_owned(),
                "seen|[]|2.5|5.125|0".to_owned()
            ],
            vec!["[2,1,0,1,0,0]".to_owned()],
            vec!["job_events|3".to_owned(), "move_analyses|0".to_owned()],
            vec![
                "benchmark_runs.queue_no|0".to_owned(),
                "matches.match_no|1".to_owned()
            ],
            vec![moves],
        ]
    );

    // The next event continues after the deleted one.
    let next_event = library
        .write(|tx| -> Result<i64> {
            tx.execute(
                "INSERT INTO job_events (job_id, event, data, created_at)
                 SELECT id, 'log', '{}', 0 FROM jobs",
                [],
            )?;
            Ok(tx.last_insert_rowid())
        })
        .await?;
    assert_eq!(next_event, 4);
    library.close().await?;

    // An existing library is never replaced.
    let refused = transfer(&pool, &fixture.path, |_| {}).await.unwrap_err();
    assert!(
        format!("{refused:#}").contains("already exists"),
        "{refused:#}"
    );
    assert_eq!(
        refused.downcast_ref(),
        Some(&TransferError::DestinationExists {
            path: fixture.path.clone()
        })
    );
    assert_eq!(fixture.files(), ["library.sqlite3"]);
    Ok(())
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn a_schema_difference_stops_the_transfer_before_it_writes(pool: PgPool) -> Result<()> {
    sqlx::query("ALTER TABLE decks ADD COLUMN color text, DROP COLUMN version")
        .execute(&pool)
        .await?;
    let fixture = fixture();
    let refused = transfer(&pool, &fixture.path, |_| {}).await.unwrap_err();
    let message = format!("{refused:#}");
    assert!(
        message.contains("decks.color: no SQLite column color"),
        "{message}"
    );
    assert!(
        message.contains("decks.version: only in SQLite"),
        "{message}"
    );
    assert!(matches!(
        refused.downcast_ref(),
        Some(TransferError::SchemaDiffers { differences }) if differences.len() == 2
    ));
    assert!(fixture.files().is_empty());
    Ok(())
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn a_library_from_another_migration_is_not_transferred(pool: PgPool) -> Result<()> {
    sqlx::query(
        "DELETE FROM _sqlx_migrations
         WHERE version = (SELECT max(version) FROM _sqlx_migrations)",
    )
    .execute(&pool)
    .await?;
    let fixture = fixture();
    let refused = transfer(&pool, &fixture.path, |_| {}).await.unwrap_err();
    assert!(
        format!("{refused:#}").contains("is at migration"),
        "{refused:#}"
    );
    assert!(matches!(
        refused.downcast_ref(),
        Some(TransferError::OtherMigration { found, expected }) if found + 1 == *expected
    ));
    assert!(fixture.files().is_empty());
    Ok(())
}

/// Progress names every copied table in order, then the verification; a
/// transfer cancelled before it starts or between tables leaves no file.
#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn a_transfer_reports_its_progress_and_stops_when_cancelled(pool: PgPool) -> Result<()> {
    use std::sync::{Arc, Mutex};

    let finished = fixture();
    let steps = Arc::new(Mutex::new(Vec::new()));
    let seen = steps.clone();
    let report = transfer_with(
        &pool,
        &finished.path,
        move |step| {
            seen.lock().unwrap().push(match step {
                TransferProgress::Copied { table, done, total } => {
                    format!("{done}/{total} {}", table.name)
                }
                TransferProgress::Verifying => "verifying".to_owned(),
            })
        },
        CancellationToken::new(),
    )
    .await?;
    let total = report.tables.len();
    let mut expected = report
        .tables
        .iter()
        .enumerate()
        .map(|(index, table)| format!("{}/{total} {}", index + 1, table.name))
        .collect::<Vec<_>>();
    expected.push("verifying".to_owned());
    assert_eq!(*steps.lock().unwrap(), expected);

    let cancelled = fixture();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let refused = transfer_with(&pool, &cancelled.path, |_| {}, cancel)
        .await
        .unwrap_err();
    assert_eq!(refused.downcast_ref(), Some(&TransferError::Cancelled));
    assert!(cancelled.files().is_empty());

    // Cancelled after the third table: no table follows, nothing is left.
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let copied = Arc::new(Mutex::new(0));
    let counted = copied.clone();
    let refused = transfer_with(
        &pool,
        &cancelled.path,
        move |step| {
            if let TransferProgress::Copied { done, .. } = step {
                *counted.lock().unwrap() = *done;
                if *done == 3 {
                    stop.cancel();
                }
            }
        },
        cancel,
    )
    .await
    .unwrap_err();
    assert_eq!(refused.downcast_ref(), Some(&TransferError::Cancelled));
    assert_eq!(*copied.lock().unwrap(), 3);
    assert!(cancelled.files().is_empty());
    Ok(())
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn competing_transfers_preserve_existing_siblings_and_publish_once(
    pool: PgPool,
) -> Result<()> {
    let fixture = fixture();
    let sentinel = fixture.directory.path().join("library.sqlite3.transfer");
    fs::write(&sentinel, b"unrelated user file")?;
    let competing = |ready: std::sync::mpsc::Sender<()>, other: std::sync::mpsc::Receiver<()>| {
        transfer_with(
            &pool,
            &fixture.path,
            move |progress| {
                if matches!(progress, TransferProgress::Verifying) {
                    ready.send(()).unwrap();
                    other.recv_timeout(Duration::from_secs(15)).unwrap();
                }
            },
            CancellationToken::new(),
        )
    };
    let (a_ready, wait_for_a) = std::sync::mpsc::channel();
    let (b_ready, wait_for_b) = std::sync::mpsc::channel();
    let (a, b) = tokio::join!(
        competing(a_ready, wait_for_b),
        competing(b_ready, wait_for_a)
    );
    let refused = match (a, b) {
        (Ok(_), Err(error)) | (Err(error), Ok(_)) => error,
        other => panic!("expected exactly one published transfer, got {other:?}"),
    };
    assert_eq!(
        refused.downcast_ref(),
        Some(&TransferError::DestinationExists {
            path: fixture.path.clone()
        })
    );
    assert_eq!(fs::read(sentinel)?, b"unrelated user file");
    assert_eq!(
        fixture.files(),
        ["library.sqlite3", "library.sqlite3.transfer"]
    );
    library::open(fixture.path.clone()).await?.close().await
}
