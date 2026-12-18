//! The main NeonDojo library file.
//!
//! [`SCHEMA`] defines the durable library format and its versioned upgrade steps.

pub(crate) mod backup;
pub(crate) mod derived;
pub mod functions;
mod selector;
pub use selector::LibraryPreview;

#[cfg(test)]
mod actions_tests;
#[cfg(test)]
mod backup_tests;
#[cfg(test)]
mod benchmarks_tests;
#[cfg(test)]
mod browse_tests;
#[cfg(test)]
mod duels_tests;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod jobs_tests;
#[cfg(test)]
mod notes_tests;
#[cfg(test)]
mod play_tests;
#[cfg(test)]
mod players_tests;
#[cfg(test)]
mod positions_tests;
#[cfg(test)]
mod practice_report_storage_tests;
#[cfg(test)]
pub(crate) mod query_tests;
#[cfg(test)]
mod study_storage_tests;
#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;

pub use crate::sqlite_store::OpenError;
use crate::{
    annotations::SUGGESTED_ANNOTATION_TAGS,
    domain_error::DomainError,
    sqlite_store::{Schema, Store, lock::FileLock},
};
use anyhow::{Context, Result, ensure};
use chrono::Utc;
use rusqlite::Transaction;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// `NDJ2` SQLite application ID identifying a NeonDojo library file.
pub const APPLICATION_ID: i32 = 0x4e44_4a32;

pub static SCHEMA: Schema = Schema {
    application_id: APPLICATION_ID,
    steps: &[
        version_1, version_2, version_3, version_4, version_5, version_6, version_7, version_8,
        version_9, version_10, version_11, version_12, version_13, version_14, version_15,
        version_16, version_17, version_18, version_19, version_20, version_21,
    ],
    functions: functions::register,
    // Released schemas are immutable. Add future changes in a new step.
    latest_unreleased: false,
};

/// Canonical JSON of the seeded `'Standard'` profile. Empty opening-book paths
/// resolve to the host's default paths when read.
pub(crate) const DEFAULT_STANDARD_CONFIGURATION: &str = r#"{"schema_version":1,"general":{"player_name":"","locale":"en","play_sounds":true},"analysis":{"engine":"neongammon","plies":3,"scope":"game","search_filter":"engine_default","error_thresholds":{"questionable":0.005,"error":0.02,"blunder":0.08,"large_blunder":0.12}},"play":{"engine":"neongammon","plies":1,"top_two":false,"default_mode":"coach","tutor_threshold":0.04,"training_auto_analysis":true,"human_player":0,"match_length":7},"appearance":{"ui_theme":"graphite","mode":"system","board_theme":"forest","checker_theme":null,"dice_theme":"match-board","cube_theme":null,"move_preview_arrow_color":"orange","move_preview_arrow_opacity":100,"bearoff_direction":"right","board_view":"arrows","analysis_board_width":null,"analysis_overview_board_width":null,"analysis_errors_board_width":null,"analysis_statistics_board_width":null,"analysis_notes_board_width":null},"opening_book":{"provider":"automatic","path":"","xg_path":""},"library":{"database_id":"","filters":{"q":"","player":"","date_from":"","date_to":"","date_field":"played","tag":"","comment":"","position_id":"","tournament":"","round":"","match_name":"","match_type":"","result":"","match_points_min":"","match_points_max":""},"sort":"created_at","direction":"desc","visible_columns":["id","white","white_pr","black","black_pr","play_mode","match_length","score","played_at","created_at","tournament","position_count","analysis_status","tags","comment"],"column_order":["id","white","white_pr","black","black_pr","play_mode","match_length","score","played_at","created_at","tournament","position_count","analysis_status","tags","comment"],"column_widths":null},"positions":{"definition":{"schema_version":1,"sort":"match"},"show_played":false,"column_widths":null,"visible_columns":["origin","game","ply","player","dice","score","loss"]},"learning":{"deck_id":"__all__","filters":{"q":"","player":"","tag":"","comment":"","position_id":"","kind":"","status":""},"generation":{"min_loss":0.04,"player":""}},"annotations":{"filters":null},"review":{"player":"","kind":"","severity":"","errors_only":true}}"#;

/// Rows every library starts with: the built-in match collections, the
/// study preferences, and the default configuration profile. `?1` is now.
const SEED: [&str; 2] = [
    "INSERT INTO databases
         (id, name, description, version, is_default, collection_only, created_at, updated_at)
     VALUES
         (x'00000000000000000000000000000001', 'My matches', '', 2, 0, 0, ?1, ?1),
         (x'00000000000000000000000000000002', 'Saved positions',
          'Internal storage for independent saved occurrences', 1, 0, 1, ?1, ?1),
         (x'00000000000000000000000000000003', 'Bot Matches', '', 1, 0, 0, ?1, ?1),
         (x'00000000000000000000000000000004', 'Paused Matches', '', 1, 0, 0, ?1, ?1),
         (x'00000000000000000000000000000005', 'Engine Duels', '', 1, 0, 0, ?1, ?1),
         (x'81a18d0f38c14db881c0a743adbc4480', 'Unsorted',
          'Matches ohne konkrete Zuordnung', 3, 1, 0, ?1, ?1)",
    "INSERT INTO learning_preferences (id, updated_at) VALUES (1, ?1)",
];

fn version_1(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v1.sql"))?;
    let now = Utc::now().timestamp_micros();
    for statement in SEED {
        tx.execute(statement, [now])?;
    }
    tx.execute(
        "INSERT INTO configuration_profiles
             (id, name, name_key, configuration, created_at, updated_at)
         VALUES (x'00000000000000000000000000000001', 'Standard', 'standard', ?1, ?2, ?2)",
        (DEFAULT_STANDARD_CONFIGURATION, now),
    )?;
    tx.execute(
        "INSERT INTO configuration_state
             (singleton, active_profile_id, current_configuration, updated_at)
         VALUES (1, x'00000000000000000000000000000001', ?1, ?2)",
        (DEFAULT_STANDARD_CONFIGURATION, now),
    )?;
    Ok(())
}

fn version_2(tx: &Transaction<'_>) -> Result<()> {
    // Pre-release imports may already have the source tables and linked notes.
    tx.execute_batch(include_str!("schema_v2.sql"))?;
    tx.execute_batch(
        "ALTER TABLE anki_card_notes ADD COLUMN audio TEXT
         CHECK (audio IS NULL OR json_type(audio) = 'object')",
    )?;
    Ok(())
}

fn version_3(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v3.sql"))?;
    Ok(())
}

fn version_4(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v4.sql"))?;
    Ok(())
}

fn version_5(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v5.sql"))?;
    Ok(())
}

fn version_6(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v6.sql"))?;
    Ok(())
}

fn version_7(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v7.sql"))?;
    Ok(())
}

fn version_8(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v8.sql"))?;
    Ok(())
}

fn version_9(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v9.sql"))?;
    Ok(())
}

fn version_10(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v10.sql"))?;
    Ok(())
}

fn version_11(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v11.sql"))?;
    Ok(())
}

fn version_12(tx: &Transaction<'_>) -> Result<()> {
    tx.execute(
        &format!(
            "WITH normalized AS MATERIALIZED (
                 SELECT a.id, (
                     SELECT json_group_array(name ORDER BY name) FROM (
                         SELECT DISTINCT nd_annotation_tag(tag.value) AS name
                         FROM json_each(a.tags) tag WHERE tag.type = 'text'
                     ) WHERE name <> ''
                 ) AS tags
                 FROM annotations a
                 WHERE json_array_length(a.tags) > 0
             )
             UPDATE annotations SET tags = normalized.tags, search_text = {}
             FROM normalized
             WHERE annotations.id = normalized.id AND annotations.tags <> normalized.tags",
            derived::annotation_search_text("annotations.comment", "normalized.tags")
        ),
        [],
    )?;
    tx.execute_batch(include_str!("schema_v12.sql"))?;
    let mut seed =
        tx.prepare("INSERT INTO annotation_tags(name) VALUES (?1) ON CONFLICT(name) DO NOTHING")?;
    for name in SUGGESTED_ANNOTATION_TAGS {
        seed.execute([name])?;
    }
    Ok(())
}

fn version_13(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v13.sql"))?;
    Ok(())
}

fn version_14(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v14.sql"))?;
    Ok(())
}

fn version_15(tx: &Transaction<'_>) -> Result<()> {
    // Loosen the date checks without rewriting match records or their indexes.
    // https://www.sqlite.org/lang_altertable.html#otheralter
    const OLD: &str = "CHECK (played_on IS date(played_on))";
    const NEW: &str =
        "CHECK (played_on IS date(played_on) OR played_on GLOB '[0-9][0-9][0-9][0-9]')";
    let version: i64 = tx.pragma_query_value(None, "schema_version", |row| row.get(0))?;
    tx.pragma_update(None, "writable_schema", true)?;
    let updated = tx.execute(
        "UPDATE sqlite_schema SET sql = replace(sql, ?1, ?2)
         WHERE type = 'table' AND name IN ('matches', 'decision_index') AND instr(sql, ?1) > 0",
        (OLD, NEW),
    );
    tx.pragma_update(None, "writable_schema", "RESET")?;
    ensure!(updated? == 2, "Expected both played date constraints");
    tx.pragma_update(None, "schema_version", version + 1)?;
    // Prepare with the reloaded schema before committing the upgrade.
    tx.prepare(
        "SELECT m.played_on, d.played_on FROM matches m JOIN decision_index d ON d.match_id = m.id",
    )?;
    Ok(())
}

fn version_16(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v16.sql"))?;
    Ok(())
}

fn version_17(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v17.sql"))?;
    Ok(())
}

fn version_18(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v18.sql"))?;
    Ok(())
}

fn version_19(tx: &Transaction<'_>) -> Result<()> {
    // Only pending work needs the instructions. Existing queued jobs predate the editor.
    tx.execute_batch("ALTER TABLE match_assessments ADD COLUMN prompt_text TEXT")?;
    tx.execute(
        "UPDATE match_assessments SET prompt_text = ?1 WHERE status = 'queued'",
        [include_str!("../match_assessment/prompt.txt")],
    )?;
    Ok(())
}

fn version_20(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v20.sql"))?;
    Ok(())
}

fn version_21(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v21.sql"))?;
    Ok(())
}

/// Open the library at `path`, creating it when the file does not exist.
///
/// This checks neither the volume nor other processes. The running app opens
/// its library through [`Library::open`].
pub async fn open(path: PathBuf) -> Result<Store> {
    Store::open(path, &SCHEMA).await
}

/// The library of a running app, owned by this process.
///
/// One writer thread orders all writes and publishes their notifications
/// inside this process, so a second process on the same file would bypass
/// both. A lock on the sibling file `<name>.lock` keeps it out, and keeps a
/// second open in this process out, until [`Library::close`] or until the
/// last clone is dropped.
#[derive(Clone)]
pub struct Library {
    root: PathBuf,
    store: Store,
    lock: Arc<Mutex<Option<FileLock>>>,
    publication: Arc<Mutex<()>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpenMode {
    OpenOrCreate,
    Existing,
    Selected(Option<i32>),
    CreateNew,
}

impl Library {
    /// Open the library at `path` for this process alone, creating the file
    /// when it does not exist. Its folder must exist on a local disk.
    pub async fn open(path: PathBuf) -> Result<Self> {
        Self::open_with(path, OpenMode::OpenOrCreate).await
    }

    /// Require an existing database with the main library identity.
    pub async fn open_existing(path: PathBuf) -> Result<Self> {
        Self::open_with(path, OpenMode::Existing).await
    }

    /// Create a library only at a new path on a supported volume.
    pub async fn create_new(path: PathBuf) -> Result<Self> {
        Self::open_with(path, OpenMode::CreateNew).await
    }

    async fn open_with(path: PathBuf, mode: OpenMode) -> Result<Self> {
        let (root, lock, selection) = tokio::task::spawn_blocking(move || -> Result<_> {
            let (root, lock) = claim(&path)?;
            let selection = backup::read_selection(&root)?;
            if mode == OpenMode::CreateNew {
                if selection.current != root {
                    return Err(OpenError::AlreadyExists { path }.into());
                }
                // Reserve the name while holding the library's lock.
                match fs::File::create_new(&root) {
                    Ok(_) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                        return Err(OpenError::AlreadyExists { path }.into());
                    }
                    Err(err) => return Err(err.into()),
                }
            }
            if let Err(error) = backup::clean_staging(&root, &selection) {
                tracing::warn!(%error, "Could not finish library restore staging cleanup");
            }
            if let Err(error) = backup::prune_generations(&root, &selection) {
                tracing::warn!(%error, "Could not prune older library generations");
            }
            Ok((root, lock, selection))
        })
        .await??;
        // A failed open drops the lock.
        let backup_root = root.clone();
        let backup_source = selection.current.clone();
        let store = Store::open_with(
            selection.current,
            &SCHEMA,
            matches!(mode, OpenMode::OpenOrCreate | OpenMode::CreateNew),
            Some(Box::new(move |from, to| {
                if let OpenMode::Selected(consent) = mode
                    && consent != Some(from)
                {
                    return Err(OpenError::UpgradeRequired {
                        found: from,
                        supported: to,
                    }
                    .into());
                }
                backup::snapshot_before_upgrade(&backup_root, &backup_source, from, to)
            })),
        )
        .await?;
        Ok(Self {
            root,
            store,
            lock: Arc::new(Mutex::new(Some(lock))),
            publication: Arc::new(Mutex::new(())),
        })
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Canonical root path of this library (where `.lock`, `.current`, and
    /// `.generations/` live).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Currently active generation SQLite file path.
    pub fn active_path(&self) -> PathBuf {
        self.store.path()
    }

    /// Previous generation file path recorded by the last restore or switch, if
    /// still present on disk.
    pub fn previous_path(&self) -> Result<Option<PathBuf>> {
        Ok(backup::read_selection(&self.root)?.previous)
    }

    /// Validate, copy, and sanitize `source` into a staged generation without
    /// touching the active library.
    pub(crate) async fn stage_restore(
        &self,
        source: PathBuf,
        default_gnubg: String,
    ) -> Result<backup::StagedRestore, DomainError> {
        let root = self.root.clone();
        let active = self.active_path();
        tokio::task::spawn_blocking(move || {
            backup::stage_restore(&root, &active, &source, &default_gnubg)
        })
        .await
        .map_err(anyhow::Error::from)?
    }

    /// Atomically publish `staged` as the active generation and switch every
    /// [`Store`] clone onto it. Callers must hold the exclusive restore
    /// maintenance lock so no reads or writes are in flight.
    pub(crate) async fn activate_restore(
        &self,
        staged: &mut backup::StagedRestore,
        default_gnubg: &str,
    ) -> Result<()> {
        let root = self.root.clone();
        let previous = self.active_path();
        let staged_path = staged.path();
        let staged_dir = staged.directory_path().to_path_buf();
        let staged_id = staged.id().to_owned();
        let default_gnubg = default_gnubg.to_owned();
        let publication = self.publication.clone();

        let prior_selection = tokio::task::spawn_blocking(move || -> Result<backup::Selection> {
            let _guard = publication
                .lock()
                .map_err(|_| anyhow::anyhow!("Library publication lock poisoned"))?;
            let selection = backup::read_selection(&root)?;
            ensure!(
                selection.current == previous,
                "The active library changed during restore"
            );
            backup::refresh_host_settings(&staged_path, &previous, &default_gnubg)?;
            backup::retain_selection(&root, &selection)?;
            backup::publish_selection(&root, &staged_path, &previous, &staged_dir)?;
            Ok(selection)
        })
        .await??;

        let new_path = staged.path();
        if let Err(error) = self.store.replace(new_path.clone(), &SCHEMA).await {
            // Roll the selector back so a subsequent restart still opens `previous`.
            let root = self.root.clone();
            let publication = self.publication.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _guard = publication.lock().ok();
                match prior_selection.previous {
                    Some(old_previous) => {
                        let _ = backup::publish_selection(
                            &root,
                            &prior_selection.current,
                            &old_previous,
                            root.parent().unwrap_or_else(|| Path::new(".")),
                        );
                    }
                    None => {
                        let _ = fs::remove_file(backup::sibling(&root, ".current"));
                    }
                }
                let _ = backup::sync_selector(&root);
            })
            .await;
            return Err(error);
        }

        // The selector now owns this generation.
        staged.keep();
        let root = self.root.clone();
        let next_selection = backup::Selection {
            current: new_path,
            previous: Some(prior_selection.current),
        };
        let publication = self.publication.clone();
        let finish = tokio::task::spawn_blocking(move || -> Result<()> {
            let _guard = publication
                .lock()
                .map_err(|_| anyhow::anyhow!("Library publication lock poisoned"))?;
            backup::sync_selector(&root)?;
            backup::retire_staging_marker(&root, &staged_id)?;
            backup::prune_generations(&root, &next_selection)
        })
        .await;
        match finish {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                tracing::warn!(%error, "Could not finish publishing the library selector");
            }
            Err(error) => {
                tracing::warn!(%error, "Library selector cleanup task failed");
            }
        }
        Ok(())
    }

    /// Switch back to the previous generation recorded before the last restore.
    /// Callers must drain active operations first.
    pub async fn switch_previous(&self) -> Result<()> {
        let root = self.root.clone();
        let current = self.active_path();
        let current_for_publish = current.clone();
        let publication = self.publication.clone();
        let target = tokio::task::spawn_blocking(move || -> Result<PathBuf> {
            let _guard = publication
                .lock()
                .map_err(|_| anyhow::anyhow!("Library publication lock poisoned"))?;
            let selection = backup::read_selection(&root)?;
            let target = selection
                .previous
                .clone()
                .filter(|path| path.is_file())
                .context("The previous library is no longer available")?;
            ensure!(
                selection.current == current_for_publish,
                "The active library changed during switch"
            );
            backup::retain_selection(&root, &selection)?;
            backup::publish_selection(
                &root,
                &target,
                &current_for_publish,
                root.parent().unwrap_or_else(|| Path::new(".")),
            )?;
            Ok(target)
        })
        .await??;

        if let Err(error) = self.store.replace(target.clone(), &SCHEMA).await {
            let root = self.root.clone();
            let publication = self.publication.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _guard = publication.lock().ok();
                let _ = backup::publish_selection(
                    &root,
                    &current,
                    &target,
                    root.parent().unwrap_or_else(|| Path::new(".")),
                );
                let _ = backup::sync_selector(&root);
            })
            .await;
            return Err(error);
        }

        let root = self.root.clone();
        let publication = self.publication.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let _guard = publication.lock().ok();
            if let Err(error) = backup::sync_selector(&root) {
                tracing::warn!(%error, "Could not finish syncing the library selector");
            }
        })
        .await;
        Ok(())
    }

    /// Finish queued writes, close every connection, and let another process
    /// open the library.
    pub async fn close(&self) -> Result<()> {
        let closed = self.store.close().await;
        // Dropping the lock releases it.
        self.lock.lock().unwrap_or_else(|e| e.into_inner()).take();
        closed
    }
}

fn library_root(path: &Path) -> Result<PathBuf> {
    let name = path.file_name().context("Choose a library file")?;
    let folder = match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    let folder = fs::canonicalize(folder)
        .with_context(|| format!("Open the library folder {}", folder.display()))
        .map_err(|error| OpenError::missing_if_not_found(path, error))?;
    ensure_local_volume(&folder).map_err(|error| OpenError::missing_if_not_found(path, error))?;
    Ok(folder.join(name))
}

/// Resolve the path, check its volume and take the library lock.
fn claim(path: &Path) -> Result<(PathBuf, FileLock)> {
    let path = library_root(path)?;
    let lock = FileLock::acquire_or(backup::sibling(&path, ".lock"), || OpenError::AlreadyOpen {
        path: path.clone(),
    })?;
    Ok((path, lock))
}

/// SQLite's locks and the shared WAL index are only reliable on a local file
/// system, so a library on a network volume is refused.
#[cfg(target_os = "macos")]
fn ensure_local_volume(folder: &Path) -> Result<()> {
    use std::{ffi::CString, mem::MaybeUninit, os::unix::ffi::OsStrExt};

    let name = CString::new(folder.as_os_str().as_bytes()).context("Invalid library path")?;
    let mut volume = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `name` is a NUL-terminated path and `volume` is writable memory
    // for one `statfs`, which the call fills in when it returns 0.
    let volume = unsafe {
        if libc::statfs(name.as_ptr(), volume.as_mut_ptr()) != 0 {
            return Err(std::io::Error::last_os_error()).context("Inspect the library volume");
        }
        volume.assume_init()
    };
    if volume.f_flags & libc::MNT_LOCAL as u32 == 0 {
        return Err(OpenError::NetworkVolume {
            folder: folder.to_owned(),
        }
        .into());
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn ensure_local_volume(_folder: &Path) -> Result<()> {
    Ok(())
}
