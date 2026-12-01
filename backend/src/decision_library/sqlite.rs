use super::{
    Decision,
    catalog::{self, Catalog},
};
use crate::{
    annotations::AnnotationUpdate,
    import::{convert_xg, parse_sgf},
    model::Position,
};
use anyhow::{Context, Result, anyhow, ensure};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

struct Match {
    id: Uuid,
    filename: String,
    hash: Vec<u8>,
    original: Vec<u8>,
    sgf: String,
    players: [String; 2],
    games: String,
    catalog: Catalog,
    rows: Vec<([u8; 16], String)>,
}

impl Match {
    fn prepare(path: &Path) -> Result<Self> {
        let file = std::fs::File::open(path)?;
        ensure!(file.metadata()?.is_file(), "Choose a regular XG file");
        let mut original = Vec::new();
        const LIMIT: u64 = 32 * 1024 * 1024;
        file.take(LIMIT + 1).read_to_end(&mut original)?;
        ensure!(original.len() as u64 <= LIMIT, "XG file exceeds 32 MiB");
        let converted = convert_xg(&original)?;
        let parsed = parse_sgf(&converted.sgf)?;
        ensure!(
            !parsed.positions.is_empty(),
            "This XG contains no checker decisions"
        );
        let id = Uuid::new_v4();
        let mut rows = Vec::with_capacity(parsed.positions.len());
        let mut occurrences = std::collections::HashMap::with_capacity(parsed.positions.len());
        for (i, p) in parsed.positions.into_iter().enumerate() {
            let position = Position {
                id: Uuid::new_v4(),
                match_uuid: id,
                ordinal: i.try_into()?,
                game_no: p.game_no,
                ply: p.ply,
                cube_enabled: Some(p.cube_enabled),
                player: p.player,
                dice: p.dice.to_vec(),
                board: p.board,
                position_id: p.position_id,
                gnubg_match_id: p.match_id,
                notation: p.notation,
            };
            occurrences.insert((p.game_no, p.ply), position.id);
            rows.push((*position.id.as_bytes(), serde_json::to_string(&position)?));
        }
        Ok(Self {
            id,
            filename: path
                .file_name()
                .and_then(|s| s.to_str())
                .context("Invalid filename")?
                .into(),
            hash: Sha256::digest(&original).to_vec(),
            original,
            catalog: Catalog::prepare(&converted.sgf, id, &occurrences)?,
            sgf: converted.sgf,
            players: parsed.players,
            games: serde_json::to_string(&parsed.games)?,
            rows,
        })
    }

    fn insert(&self, tx: &Transaction<'_>) -> Result<Uuid> {
        if let Some(id) = tx
            .query_row("SELECT id FROM matches WHERE hash=?1", [&self.hash], |r| {
                r.get::<_, [u8; 16]>(0)
            })
            .optional()?
        {
            return Ok(Uuid::from_bytes(id));
        }
        let id = self.id.as_bytes();
        tx.execute(
            "INSERT INTO matches(id,filename,hash,original,sgf,white,black,games,decision_count)
            VALUES(?,?,?,?,?,?,?,?,?)",
            params![
                id,
                self.filename,
                self.hash,
                self.original,
                self.sgf,
                self.players[0],
                self.players[1],
                self.games,
                self.rows.len()
            ],
        )?;
        let mut insert = tx.prepare_cached(
            "INSERT INTO decisions(id,match_id,ordinal,position) VALUES(?,?,?,?)",
        )?;
        for (i, (target, position)) in self.rows.iter().enumerate() {
            insert.execute(params![target, id, i, position])?;
        }
        self.catalog.insert(tx, self.id)?;
        Ok(self.id)
    }
}

type Import = (Match, oneshot::Sender<Result<Uuid>>);
type Note = (Uuid, AnnotationUpdate, oneshot::Sender<Result<i64>>);

pub struct Library {
    path: PathBuf,
    imports: mpsc::Sender<Import>,
    notes: mpsc::Sender<Note>,
}

fn writer(path: &Path) -> Result<Connection> {
    let mut db = Connection::open(path)?;
    let identity = |db: &Connection| {
        db.query_row(
            "SELECT application_id,user_version,(SELECT count(*) FROM sqlite_schema)
         FROM pragma_application_id,pragma_user_version",
            [],
            |row| {
                Ok((
                    row.get::<_, i32>(0)?,
                    row.get::<_, i32>(1)?,
                    row.get::<_, i32>(2)?,
                ))
            },
        )
    };
    let version = identity(&db)?;
    const APP_ID: i32 = 0x4e444a31;
    ensure!(
        version == (0, 0, 0) || version.0 == APP_ID && (1..=2).contains(&version.1),
        "Unsupported decision library"
    );
    db.execute_batch("PRAGMA page_size=4096; PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF;")?;
    let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
    let size: i32 = db.query_row("PRAGMA page_size", [], |r| r.get(0))?;
    ensure!(
        mode == "wal" && size == 4096,
        "Decision library requires 4 KiB WAL pages"
    );
    db.execute_batch("PRAGMA synchronous=FULL; PRAGMA fullfsync=ON; PRAGMA cache_size=-16384; PRAGMA wal_autocheckpoint=32768")?;
    if version.1 < 2 {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = identity(&tx)?;
        if current == (0, 0, 0) {
            tx.execute_batch(include_str!("schema.sql"))?;
            tx.pragma_update(None, "application_id", APP_ID)?;
        } else {
            ensure!(
                current.0 == APP_ID && (1..=2).contains(&current.1),
                "Unsupported decision library"
            );
        }
        if current.1 < 2 {
            catalog::migrate(&tx)?;
        }
        tx.commit()?;
    }
    Ok(db)
}

impl Library {
    pub(super) async fn open(path: PathBuf) -> Result<Self> {
        let db_path = path.clone();
        let mut db = tokio::task::spawn_blocking(move || writer(&db_path)).await??;
        let (imports, mut work) = mpsc::channel::<Import>(1);
        let (notes, mut pending) = mpsc::channel::<Note>(1);
        let handle = tokio::runtime::Handle::current();
        let checkpoint_path = path.clone();
        std::thread::Builder::new()
            .name("neondojo-sqlite-writer".into())
            .spawn(move || {
                let mut matches_since_checkpoint = 0;
                let mut checkpoint: Option<tokio::task::JoinHandle<()>> = None;
                loop {
                    let (job, note) = handle.block_on(async {
                        tokio::select! {
                            biased;
                            Some(job) = work.recv() => (Some(job), None),
                            Some(note) = pending.recv() => (work.try_recv().ok(), Some(note)),
                            else => (None,None),
                        }
                    });
                    if job.is_none() && note.is_none() {
                        break;
                    }
                    if write_group(&mut db, job, note, &mut pending) {
                        matches_since_checkpoint += 1;
                    }
                    if matches_since_checkpoint >= 32
                        && checkpoint.as_ref().is_none_or(|task| task.is_finished())
                    {
                        matches_since_checkpoint = 0;
                        let path = checkpoint_path.clone();
                        checkpoint = Some(handle.spawn_blocking(move || {
                            if let Err(error) = passive_checkpoint(&path) {
                                eprintln!("SQLite passive checkpoint failed: {error}");
                            }
                        }));
                    }
                }
            })?;
        Ok(Self {
            path,
            imports,
            notes,
        })
    }

    pub(super) async fn import(&self, path: PathBuf) -> Result<Uuid> {
        let data = tokio::task::spawn_blocking(move || Match::prepare(&path)).await??;
        let (reply, result) = oneshot::channel();
        self.imports
            .send((data, reply))
            .await
            .map_err(|_| anyhow!("SQLite writer stopped"))?;
        result.await?
    }

    pub(super) async fn save(&self, id: Uuid, update: AnnotationUpdate) -> Result<i64> {
        let (reply, result) = oneshot::channel();
        self.notes
            .send((id, update, reply))
            .await
            .map_err(|_| anyhow!("SQLite writer stopped"))?;
        result.await?
    }

    async fn read<T: Send + 'static>(
        &self,
        f: impl FnOnce(Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            f(Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_ONLY,
            )?)
        })
        .await?
    }

    pub(super) async fn reopen(&self) -> Result<Option<(Uuid, i32)>> {
        self.read(|db| {
            let saved = db.query_row(
                "SELECT match_id,ordinal FROM decisions WHERE id=(SELECT decision_id FROM resume WHERE slot=1)",
                [], |r| Ok((r.get::<_, [u8;16]>(0)?,r.get(1)?)),
            ).optional()?;
            let target = match saved {
                Some(target) => Some(target),
                None => db.query_row("SELECT id,0 FROM matches ORDER BY rowid DESC LIMIT 1", [], |r| Ok((r.get(0)?,r.get(1)?))).optional()?,
            };
            Ok(target.map(|(id,ordinal)| (Uuid::from_bytes(id),ordinal)))
        }).await
    }

    pub(super) async fn decision(&self, id: Uuid, ordinal: i32) -> Result<Decision> {
        self.read(move |db| {
            let (filename, white, black, count, position, comment, version, source_move_no) = db.query_row(
                "SELECT m.filename,m.white,m.black,m.decision_count,d.position,d.comment,d.version,e.move_no
                FROM matches m JOIN decisions d ON m.id=d.match_id JOIN match_moves e ON e.position_uuid=d.id WHERE m.id=? AND d.ordinal=?",
                params![id.as_bytes(), ordinal],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get::<_, String>(4)?,
                        r.get(5)?,
                        r.get(6)?,r.get(7)?,
                    ))
                },
            )?;
            let position:Position = serde_json::from_str(&position)?;
            Ok(Decision {
                filename,
                players: [white, black],
                count,
                source_move_no,
                analysis: catalog::analysis(&db,position.id)?,
                position,
                comment,
                version,
                tags: vec![],
            })
        })
        .await
    }
}

fn passive_checkpoint(path: &Path) -> Result<()> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.execute_batch(
        "PRAGMA synchronous=FULL; PRAGMA fullfsync=ON; PRAGMA wal_checkpoint(PASSIVE)",
    )?;
    Ok(())
}

fn write_group(
    db: &mut Connection,
    job: Option<Import>,
    mut note: Option<Note>,
    pending: &mut mpsc::Receiver<Note>,
) -> bool {
    let mut imported = None;
    let mut saved = None;
    let result: Result<()> = (|| {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some((data, _)) = &job {
            imported = Some(data.insert(&tx)?);
            if note.is_none() {
                note = pending.try_recv().ok();
            }
        }
        if let Some((id, update, _)) = &note {
            let target = id.as_bytes();
            let changed = tx.execute(
                "UPDATE decisions SET comment=?,version=version+1 WHERE id=? AND version=?",
                params![update.comment, target, update.expected_version],
            )?;
            if changed == 1 {
                tx.execute("INSERT INTO resume VALUES(1,?) ON CONFLICT(slot) DO UPDATE SET decision_id=excluded.decision_id", [&target])?;
                saved = Some(update.expected_version + 1);
            }
        }
        tx.commit()?;
        Ok(())
    })();
    let new_match = result.is_ok()
        && job
            .as_ref()
            .is_some_and(|(data, _)| Some(data.id) == imported);
    let committed = || result.as_ref().map_err(|e| anyhow!("{e:#}"));
    if let Some((_, reply)) = job {
        let _ = reply.send(committed().and_then(|_| imported.context("Match import failed")));
    }
    if let Some((_, _, reply)) = note {
        let _ = reply.send(
            committed().and_then(|_| saved.context("Annotation changed; reload before saving")),
        );
    }
    new_match
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decision_library::DecisionLibrary;

    fn wc2014() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg")
    }

    #[tokio::test]
    async fn stale_save_and_duplicate_import_preserve_late_note_after_reopen() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite");
        let library = DecisionLibrary::Sqlite(Library::open(path.clone()).await?);
        let first = library.import(wc2014()).await?;
        assert_eq!(first.count, 460);
        let late = library.decision(first.position.match_uuid, 459).await?;
        assert_eq!((late.position.game_no, late.position.ply), (10, 65));
        assert_eq!(library.save(&late, "Study bearoff".into()).await?, 1);
        assert!(library.save(&late, "Stale draft".into()).await.is_err());
        assert_eq!(
            library.import(wc2014()).await?.position.id,
            first.position.id
        );
        drop(library);
        let reopened = DecisionLibrary::Sqlite(Library::open(path).await?)
            .reopen()
            .await?
            .unwrap();
        assert_eq!(reopened.position.id, late.position.id);
        assert_eq!(reopened.position.position_id, "FAAAGAAAAAAAAA");
        assert_eq!(reopened.position.gnubg_match_id, "EQFuAZAASAAE");
        assert_eq!(
            (reopened.comment.as_str(), reopened.version),
            ("Study bearoff", 1)
        );
        Ok(())
    }

    #[test]
    fn version_one_catalog_backfill_preserves_occurrences_and_rolls_back_on_error() -> Result<()> {
        for damaged in [false, true] {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("library.sqlite");
            let mut db = writer(&path)?;
            let data = Match::prepare(&wc2014())?;
            let target = data.rows.last().unwrap().0;
            let tx = db.transaction()?;
            data.insert(&tx)?;
            tx.execute(
                "UPDATE decisions SET comment='Bearoff note',version=1 WHERE id=?",
                [target],
            )?;
            tx.execute("INSERT INTO resume VALUES(1,?)", [target])?;
            // Recreate the prior schema with its existing saved note and occurrence IDs.
            tx.execute_batch(
                "DROP TABLE imported_analyses; DROP TABLE match_moves; PRAGMA user_version=1",
            )?;
            if damaged {
                tx.execute("UPDATE matches SET sgf='invalid'", [])?;
            }
            tx.commit()?;
            drop(db);
            let opened = writer(&path);
            assert_eq!(opened.is_err(), damaged);
            let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let version: i32 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
            assert_eq!(version, if damaged { 1 } else { 2 });
            let (id, note, revision): ([u8;16],String,i32) = db.query_row(
                "SELECT d.id,d.comment,d.version FROM resume r JOIN decisions d ON d.id=r.decision_id",
                [], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)))?;
            assert_eq!((id, note.as_str(), revision), (target, "Bearoff note", 1));
            if damaged {
                let tables:i32 = db.query_row("SELECT count(*) FROM sqlite_schema WHERE name IN ('match_moves','imported_analyses')",[], |r|r.get(0))?;
                assert_eq!(tables, 0);
            } else {
                let records = catalog::analysis(&db, Uuid::from_bytes(target))?;
                assert_eq!(records.len(), 1);
                assert_eq!(records[0].source_move_no, 67);
                assert_eq!(records[0].candidates[0].equity, Some(1.0));
            }
        }
        Ok(())
    }

    #[test]
    fn pending_note_and_match_share_the_commit_outcome() -> Result<()> {
        for fail_commit in [false, true] {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("library.sqlite");
            let mut db = writer(&path)?;
            if fail_commit {
                db.execute_batch("CREATE TABLE failure(target TEXT REFERENCES decisions(id) DEFERRABLE INITIALLY DEFERRED);
                    CREATE TRIGGER reject_group AFTER INSERT ON resume BEGIN INSERT INTO failure VALUES('missing'); END;")?;
            }
            let data = Match::prepare(&wc2014())?;
            let target = Uuid::from_bytes(data.rows.last().unwrap().0);
            let (send_note, mut queued) = mpsc::channel(1);
            let (note_reply, mut saved) = oneshot::channel();
            send_note
                .try_send((
                    target,
                    AnnotationUpdate {
                        expected_version: 0,
                        comment: "Late note".into(),
                        tags: vec![],
                    },
                    note_reply,
                ))
                .unwrap();
            let (import_reply, mut imported) = oneshot::channel();
            write_group(&mut db, Some((data, import_reply)), None, &mut queued);
            assert_eq!(imported.try_recv()?.is_err(), fail_commit);
            assert_eq!(saved.try_recv()?.is_err(), fail_commit);
            let reader = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let counts: (i32,i32,i32,i32,i32) = reader.query_row(
                "SELECT (SELECT count(*) FROM matches),count(*),coalesce(sum(version),0),
                 (SELECT count(*) FROM match_moves),(SELECT count(*) FROM imported_analyses) FROM decisions",
                [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)),
            )?;
            assert_eq!(
                counts,
                if fail_commit {
                    (0, 0, 0, 0, 0)
                } else {
                    (1, 460, 1, 487, 738)
                }
            );
        }
        Ok(())
    }
}
