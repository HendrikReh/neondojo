//! The settings area on the SQLite library: installation settings, the
//! opening-book choice, the NeonGammon installation, and the configuration
//! with its named profiles.
//!
//! PostgreSQL held one transaction and an advisory lock across the engine and
//! book checks. Here an operation that needs such a check reads a
//! [`Snapshot`], checks outside any transaction, and commits only while the
//! snapshot is still current ([`unchanged`]). Every change to a profile or to
//! the current configuration raises the state revision, and every change to
//! the installation settings raises their version, so those two numbers stand
//! for everything a snapshot shows.

use super::store::{ProfileSettings, configuration, revision, value};
use super::validation::{changed_resources_with, enum_string, normalize, resources_with};
use super::*;
use crate::{
    opening_book::BookConfig,
    profiles::{
        ActivateConfigurationProfile, ConfigurationValidation, CreateConfigurationProfile,
        DeleteConfigurationProfile, ProfileSourceAction, RenameConfigurationProfile,
        SaveConfigurationProfile, ValidateConfigurationProfile,
    },
    settings::{AppSettings, OpenSageInstallation},
    sqlite_store::{
        Store, WriteTx,
        codec::{Flag, Id, Json, Micros},
        functions::fold,
    },
};
use rusqlite::{Connection, OptionalExtension, Row, types::FromSqlError};
use unicode_normalization::UnicodeNormalization;

/// Create the settings rows a library does not start with: their defaults
/// depend on this host.
pub(crate) async fn ensure_rows(library: &Store, gnubg: &str) -> anyhow::Result<()> {
    let gnubg = gnubg.to_owned();
    let book = crate::opening_book::default_path();
    let xg_book = crate::opening_book::xg_book::default_path();
    library
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "INSERT INTO app_settings (singleton, gnubg_path) VALUES (1, ?1)
                 ON CONFLICT (singleton) DO NOTHING",
                [&gnubg],
            )?;
            tx.execute(
                "INSERT INTO opening_book_settings (singleton, path) VALUES (1, ?1)
                 ON CONFLICT (singleton) DO NOTHING",
                [&book],
            )?;
            tx.execute(
                "UPDATE opening_book_settings SET xg_path = ?1 WHERE singleton = 1 AND xg_path = ''",
                [&xg_book],
            )?;
            Ok(())
        })
        .await
}

fn text_enum<T: serde::de::DeserializeOwned>(text: String) -> rusqlite::Result<T> {
    serde_json::from_value(Value::String(text)).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(FromSqlError::Other(error.into())),
        )
    })
}

/// The installation settings and the GNUbg version recorded with them.
pub(crate) fn settings(db: &Connection) -> rusqlite::Result<(AppSettings, Option<String>)> {
    db.query_row(
        "SELECT * FROM app_settings WHERE singleton = 1",
        [],
        |row| {
            let settings = AppSettings {
                default_play_mode: text_enum(row.get("default_play_mode")?)?,
                tutor_threshold: row.get("tutor_threshold")?,
                training_auto_analysis: row.get::<_, Flag>("training_auto_analysis")?.0,
                version: row.get("version")?,
                player_name: row.get("player_name")?,
                analysis_engine: row.get("analysis_engine")?,
                analysis_plies: row.get("analysis_plies")?,
                play_engine: row.get("play_engine")?,
                play_plies: row.get("play_plies")?,
                play_top_two: row.get::<_, Flag>("play_top_two")?.0,
                gnubg_path: row.get("gnubg_path")?,
                gnubg_threads: row.get("gnubg_threads")?,
                gnubg_play_threads: row.get("gnubg_play_threads")?,
                open_sage_threads: row.get("open_sage_threads")?,
                open_sage_play_threads: row.get("open_sage_play_threads")?,
                parallel_analysis_jobs: row.get("parallel_analysis_jobs")?,
                bearoff_direction: row.get("bearoff_direction")?,
            };
            Ok((settings, row.get("gnubg_version")?))
        },
    )
}

/// Save the settings that belong to this installation rather than to a
/// profile, as revision `expected + 1`.
pub(crate) fn save_host_settings(
    db: &Connection,
    settings: &AppSettings,
    gnubg_version: &str,
) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE app_settings SET version = ?1 + 1, gnubg_path = ?2, gnubg_version = ?3,
             gnubg_threads = ?4, open_sage_threads = ?5, gnubg_play_threads = ?6,
             open_sage_play_threads = ?7, parallel_analysis_jobs = ?8
         WHERE singleton = 1",
        (
            settings.version,
            &settings.gnubg_path,
            gnubg_version,
            settings.gnubg_threads,
            settings.open_sage_threads,
            settings.gnubg_play_threads,
            settings.open_sage_play_threads,
            settings.parallel_analysis_jobs,
        ),
    )?;
    Ok(())
}

pub(crate) fn book(db: &Connection) -> rusqlite::Result<BookConfig> {
    db.query_row(
        "SELECT version, provider, path, xg_path FROM opening_book_settings WHERE singleton = 1",
        [],
        |row| {
            Ok(BookConfig {
                version: row.get(0)?,
                provider: row.get(1)?,
                path: row.get(2)?,
                xg_path: row.get(3)?,
            })
        },
    )
}

/// One book save is one revision, whether or not it changed a value.
pub(crate) fn raise_book_version(db: &Connection, expected: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE opening_book_settings SET version = ?1 + 1 WHERE singleton = 1",
        [expected],
    )?;
    Ok(())
}

pub(crate) fn installation(db: &Connection) -> rusqlite::Result<OpenSageInstallation> {
    db.query_row(
        "SELECT version, python_path, snapshot FROM engine_installations
         WHERE engine_id = 'bgsage'",
        [],
        |row| {
            Ok(OpenSageInstallation {
                version: row.get(0)?,
                python_path: row.get(1)?,
                snapshot: row
                    .get::<_, Option<Json<_>>>(2)?
                    .map(|Json(snapshot)| snapshot),
            })
        },
    )
}

/// Record a verified NeonGammon installation over revision `expected`.
/// `None` when the installation changed in the meantime.
pub(crate) fn save_installation(
    db: &Connection,
    expected: i64,
    snapshot: &crate::engines::SageSnapshot,
) -> rusqlite::Result<Option<OpenSageInstallation>> {
    let saved = db.execute(
        "UPDATE engine_installations SET version = version + 1, python_path = ?2, snapshot = ?3
         WHERE engine_id = 'bgsage' AND version = ?1",
        (expected, &snapshot.python, Json(snapshot)),
    )?;
    if saved == 0 {
        return Ok(None);
    }
    installation(db).map(Some)
}

pub(crate) fn error_thresholds(db: &Connection) -> rusqlite::Result<ErrorThresholds> {
    let saved: Option<Json<Value>> = db
        .query_row(
            "SELECT current_configuration -> '$.analysis.error_thresholds'
             FROM configuration_state WHERE singleton = 1",
            [],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    if let Some(Json(value)) = saved {
        match serde_json::from_value::<ErrorThresholds>(value) {
            Ok(thresholds) if thresholds.valid() => return Ok(thresholds),
            _ => tracing::warn!("Invalid saved error thresholds; using defaults"),
        }
    }
    Ok(ErrorThresholds::default())
}

const PROFILE_SELECT: &str =
    "SELECT id, name, revision, configuration, created_at, updated_at FROM configuration_profiles";

type ProfileRow = (Uuid, String, i64, Value, DateTime<Utc>, DateTime<Utc>);

fn profile_row(row: &Row<'_>) -> rusqlite::Result<ProfileRow> {
    Ok((
        row.get::<_, Id>(0)?.0,
        row.get(1)?,
        row.get(2)?,
        row.get::<_, Json<Value>>(3)?.0,
        row.get::<_, Micros>(4)?.0,
        row.get::<_, Micros>(5)?.0,
    ))
}

fn decode_profile(row: ProfileRow) -> Result<ConfigurationProfile> {
    let (id, name, revision, saved, created_at, updated_at) = row;
    Ok(ConfigurationProfile {
        id,
        name,
        revision,
        configuration: configuration(saved)?,
        created_at,
        updated_at,
    })
}

fn profile(db: &Connection, id: Uuid) -> Result<ConfigurationProfile> {
    let row = db
        .query_row(
            &format!("{PROFILE_SELECT} WHERE id = ?1"),
            [Id(id)],
            profile_row,
        )
        .optional()?
        .ok_or_else(|| {
            ConfigurationError::new(
                StatusCode::NOT_FOUND,
                "profile_not_found",
                "Profile not found",
            )
        })?;
    decode_profile(row)
}

/// All profiles in display order.
fn profiles(db: &Connection) -> Result<Vec<ConfigurationProfile>> {
    let mut statement = db.prepare(&format!("{PROFILE_SELECT} ORDER BY name_key, id"))?;
    let rows = statement
        .query_map([], profile_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter().map(decode_profile).collect()
}

fn initialized(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM configuration_state)",
        [],
        |row| Ok(row.get::<_, Flag>(0)?.0),
    )
}

fn state(db: &Connection) -> Result<ConfigurationState> {
    let row: Option<(i64, Id, Json<Value>)> = db
        .query_row(
            "SELECT revision, active_profile_id, current_configuration
             FROM configuration_state WHERE singleton = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let (revision, Id(active), Json(current)) = row.ok_or_else(|| {
        ConfigurationError::new(
            StatusCode::CONFLICT,
            "configuration_not_initialized",
            "Configuration has not been initialized",
        )
    })?;
    let active_profile = profile(db, active)?;
    let current_configuration = configuration(current)?;
    let differences = super::differences(&active_profile.configuration, &current_configuration);
    Ok(ConfigurationState {
        revision,
        active_profile,
        current_configuration,
        dirty: !differences.is_empty(),
        differences,
        profile: None,
        initialization_warnings: vec![],
    })
}

/// A profile name as displayed and its key for the unique index: NFC, and
/// folded like `nd_lower`.
fn name(name: &str) -> Result<(String, String)> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err(ConfigurationError::invalid(
            "name",
            "Profile name must contain 1–80 characters and no control characters",
        ));
    }
    let display: String = trimmed.nfc().collect();
    if display.chars().count() > 80 {
        return Err(ConfigurationError::invalid(
            "name",
            "Profile name must contain at most 80 characters",
        ));
    }
    let key = fold(&display);
    Ok((display, key))
}

fn exists(db: &Connection, table: &str, id: &str) -> rusqlite::Result<bool> {
    let Ok(id) = Uuid::parse_str(id) else {
        return Ok(false);
    };
    db.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE id = ?1)"),
        [Id(id)],
        |row| Ok(row.get::<_, Flag>(0)?.0),
    )
}

/// The only statement that changes profile settings in `app_settings`.
fn project_profile_settings(db: &Connection, settings: &ProfileSettings) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE app_settings SET version = version + 1, player_name = ?1, analysis_engine = ?2,
             analysis_plies = ?3, play_engine = ?4, play_plies = ?5, bearoff_direction = ?6,
             default_play_mode = ?7, tutor_threshold = ?8, training_auto_analysis = ?9,
             play_top_two = ?10
         WHERE singleton = 1 AND NOT (player_name IS ?1 AND analysis_engine IS ?2
             AND analysis_plies IS ?3 AND play_engine IS ?4 AND play_plies IS ?5
             AND bearoff_direction IS ?6 AND default_play_mode IS ?7 AND tutor_threshold IS ?8
             AND training_auto_analysis IS ?9 AND play_top_two IS ?10)",
        rusqlite::params![
            settings.player_name,
            enum_string(&settings.analysis_engine),
            settings.analysis_plies,
            enum_string(&settings.play_engine),
            settings.play_plies,
            enum_string(&settings.bearoff_direction),
            enum_string(&settings.default_play_mode),
            settings.tutor_threshold,
            Flag(settings.training_auto_analysis),
            Flag(settings.play_top_two),
        ],
    )?;
    Ok(())
}

/// The only statement that changes a saved book choice. Only the defaults of
/// a new library are filled in elsewhere, by [`ensure_rows`].
fn project_book(db: &Connection, book: &ConfigurationBook) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE opening_book_settings SET version = version + 1, provider = ?1, path = ?2,
             xg_path = ?3
         WHERE singleton = 1 AND NOT (provider IS ?1 AND path IS ?2 AND xg_path IS ?3)",
        (enum_string(&book.provider), &book.path, &book.xg_path),
    )?;
    Ok(())
}

fn project(db: &Connection, config: &ProfileConfiguration) -> rusqlite::Result<()> {
    project_profile_settings(db, &ProfileSettings::from(config))?;
    project_book(db, &config.opening_book)
}

/// The one way to change the current configuration. The profile settings that
/// engine, job and book code read from their own tables follow it.
fn write_state(tx: &WriteTx<'_>, config: &ProfileConfiguration, active: Uuid) -> Result<()> {
    project(tx, config)?;
    tx.execute(
        "UPDATE configuration_state SET revision = revision + 1, current_configuration = ?1,
             active_profile_id = ?2, updated_at = ?3
         WHERE singleton = 1",
        (Json(value(config)), Id(active), Micros(tx.now())),
    )?;
    Ok(())
}

fn bump(tx: &WriteTx<'_>) -> Result<()> {
    tx.execute(
        "UPDATE configuration_state SET revision = revision + 1, updated_at = ?1
         WHERE singleton = 1",
        [Micros(tx.now())],
    )?;
    Ok(())
}

fn save_profile_configuration(
    tx: &WriteTx<'_>,
    id: Uuid,
    config: &ProfileConfiguration,
) -> Result<()> {
    tx.execute(
        "UPDATE configuration_profiles SET configuration = ?2, revision = revision + 1,
             updated_at = ?3
         WHERE id = ?1",
        (Id(id), Json(value(config)), Micros(tx.now())),
    )?;
    Ok(())
}

/// Compare the effective configuration so a legacy row with defaulted fields
/// also keeps its revision. Refresh the derived settings tables in either case.
fn edit_current_settings(
    tx: &WriteTx<'_>,
    edit: impl FnOnce(&mut ProfileConfiguration),
) -> Result<()> {
    let state = state(tx)?;
    let mut config = state.current_configuration;
    let before = value(&config);
    edit(&mut config);
    if value(&config) == before {
        return Ok(project(tx, &config)?);
    }
    write_state(tx, &config, state.active_profile.id)
}

/// Saves the profile settings of a settings save. Until the configuration is
/// initialized, which imports them, the settings table is their only place.
pub(crate) fn save_app(tx: &WriteTx<'_>, app: &AppSettings) -> Result<()> {
    let settings = ProfileSettings::from(app);
    if !initialized(tx)? {
        return Ok(project_profile_settings(tx, &settings)?);
    }
    edit_current_settings(tx, |config| settings.apply(config))
}

/// Saves the book choice of an opening-book save, like [`save_app`].
pub(crate) fn save_book(tx: &WriteTx<'_>, book: &BookConfig) -> Result<()> {
    let book = ConfigurationBook::from(book);
    if !initialized(tx)? {
        return Ok(project_book(tx, &book)?);
    }
    edit_current_settings(tx, |config| config.opening_book = book)
}

/// What an operation saw before its engine and book checks.
struct Snapshot {
    state: ConfigurationState,
    host: AppSettings,
}

fn snapshot(db: &Connection) -> Result<Snapshot> {
    Ok(Snapshot {
        state: state(db)?,
        host: settings(db)?.0,
    })
}

/// Inside the committing write: nothing a snapshot showed has changed since.
fn unchanged(db: &Connection, seen: &Snapshot) -> Result<()> {
    let state_revision: i64 = db.query_row(
        "SELECT revision FROM configuration_state WHERE singleton = 1",
        [],
        |row| row.get(0),
    )?;
    revision(seen.state.revision, state_revision)?;
    revision(seen.host.version, settings(db)?.0.version)
}

fn available(issues: Vec<ConfigurationIssue>) -> Result<()> {
    if issues.is_empty() {
        Ok(())
    } else {
        Err(ConfigurationError::resources(issues))
    }
}

pub(crate) async fn read(library: &Store) -> Result<ConfigurationState> {
    library.read(state).await
}

pub(crate) async fn initialize_from_legacy(
    library: &Store,
    mut config: ProfileConfiguration,
    expected_versions: Option<(i64, i64)>,
) -> Result<ConfigurationState> {
    library
        .write(move |tx| {
            if initialized(tx)? {
                return state(tx);
            }
            let (app, _) = settings(tx)?;
            let book = book(tx)?;
            if let Some((settings_version, book_version)) = expected_versions {
                revision(settings_version, app.version)?;
                revision(book_version, book.version)?;
            }
            ProfileSettings::from(&app).apply(&mut config);
            config.opening_book = ConfigurationBook::from(&book);
            let mut warnings = vec![];
            if !config.library.database_id.is_empty()
                && !exists(tx, "databases", &config.library.database_id)?
            {
                config.library.database_id.clear();
                warnings.push(ConfigurationIssue {
                    path: "library.database_id".into(),
                    code: "legacy_reference_missing".into(),
                    engine: None,
                    message:
                        "The previously selected database no longer exists; all databases are shown"
                            .into(),
                });
            }
            if !config.learning.is_collection_scope()
                && !exists(tx, "decks", &config.learning.deck_id)?
            {
                config.learning.deck_id = "__all__".into();
                warnings.push(ConfigurationIssue {
                    path: "learning.deck_id".into(),
                    code: "legacy_reference_missing".into(),
                    engine: None,
                    message: "The previously selected deck no longer exists; all cards were selected during migration".into(),
                });
            }
            let config = normalize(config)?;
            let id = Uuid::new_v4();
            let now = Micros(tx.now());
            tx.execute(
                "INSERT INTO configuration_profiles
                     (id, name, name_key, configuration, created_at, updated_at)
                 VALUES (?1, 'Standard', 'standard', ?2, ?3, ?3)",
                (Id(id), Json(value(&config)), now),
            )?;
            tx.execute(
                "INSERT INTO configuration_state
                     (singleton, active_profile_id, current_configuration, updated_at)
                 VALUES (1, ?1, ?2, ?3)",
                (Id(id), Json(value(&config)), now),
            )?;
            let mut result = state(tx)?;
            result.initialization_warnings = warnings;
            Ok(result)
        })
        .await
}

pub(crate) async fn update(
    app: &AppState,
    library: &Store,
    input: UpdateConfiguration,
) -> Result<ConfigurationState> {
    let config = normalize(input.configuration)?;
    let expected = input.expected_revision;
    let seen = library
        .read(move |db| {
            let seen = snapshot(db)?;
            revision(expected, seen.state.revision)?;
            Ok::<_, ConfigurationError>(seen)
        })
        .await?;
    let changed = value(&config) != value(&seen.state.current_configuration);
    if changed {
        available(
            changed_resources_with(app, &seen.host, &seen.state.current_configuration, &config)
                .await?,
        )?;
    }
    library
        .write(move |tx| {
            unchanged(tx, &seen)?;
            if changed {
                write_state(tx, &config, seen.state.active_profile.id)?;
            }
            state(tx)
        })
        .await
}

pub(crate) async fn restore(
    app: &AppState,
    library: &Store,
    input: RestoreConfiguration,
) -> Result<ConfigurationState> {
    let seen = library
        .read(move |db| {
            let seen = snapshot(db)?;
            revision(input.expected_state_revision, seen.state.revision)?;
            revision(
                input.expected_profile_revision,
                seen.state.active_profile.revision,
            )?;
            Ok::<_, ConfigurationError>(seen)
        })
        .await?;
    let config = normalize(seen.state.active_profile.configuration.clone())?;
    available(resources_with(app, &seen.host, &config, true, true).await?)?;
    library
        .write(move |tx| {
            unchanged(tx, &seen)?;
            if seen.state.dirty {
                write_state(tx, &config, seen.state.active_profile.id)?;
            }
            state(tx)
        })
        .await
}

pub(crate) async fn availability(
    app: &AppState,
    library: &Store,
) -> Result<ConfigurationAvailability> {
    let seen = library.read(snapshot).await?;
    let issues = resources_with(
        app,
        &seen.host,
        &seen.state.current_configuration,
        true,
        true,
    )
    .await?;
    Ok(ConfigurationAvailability {
        revision: seen.state.revision,
        valid: issues.is_empty(),
        issues,
    })
}

pub(crate) async fn list_profiles(library: &Store) -> Result<Vec<ConfigurationProfile>> {
    library.read(profiles).await
}

pub(crate) async fn get_profile(library: &Store, id: Uuid) -> Result<ConfigurationProfile> {
    library.read(move |db| profile(db, id)).await
}

pub(crate) async fn create_profile(
    app: &AppState,
    library: &Store,
    input: CreateConfigurationProfile,
) -> Result<ConfigurationState> {
    let config = normalize(input.configuration)?;
    let expected = input.expected_state_revision;
    let seen = library
        .read(move |db| {
            let seen = snapshot(db)?;
            revision(expected, seen.state.revision)?;
            Ok::<_, ConfigurationError>(seen)
        })
        .await?;
    let (name, key) = name(&input.name)?;
    available(resources_with(app, &seen.host, &config, true, true).await?)?;
    library
        .write(move |tx| {
            unchanged(tx, &seen)?;
            let id = Uuid::new_v4();
            tx.execute(
                "INSERT INTO configuration_profiles
                     (id, name, name_key, configuration, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
                (Id(id), name, key, Json(value(&config)), Micros(tx.now())),
            )?;
            write_state(tx, &config, id)?;
            let mut result = state(tx)?;
            result.profile = Some(result.active_profile.clone());
            Ok(result)
        })
        .await
}

pub(crate) async fn rename_profile(
    library: &Store,
    id: Uuid,
    input: RenameConfigurationProfile,
) -> Result<ConfigurationState> {
    library
        .write(move |tx| {
            let before = state(tx)?;
            revision(input.expected_state_revision, before.revision)?;
            let target = profile(tx, id)?;
            revision(input.expected_profile_revision, target.revision)?;
            let (name, key) = name(&input.name)?;
            if target.name != name {
                tx.execute(
                    "UPDATE configuration_profiles SET name = ?2, name_key = ?3,
                         revision = revision + 1, updated_at = ?4
                     WHERE id = ?1",
                    (Id(id), name, key, Micros(tx.now())),
                )?;
                bump(tx)?;
            }
            let mut result = state(tx)?;
            result.profile = Some(profile(tx, id)?);
            Ok(result)
        })
        .await
}

pub(crate) async fn save_profile_snapshot(
    app: &AppState,
    library: &Store,
    id: Uuid,
    input: SaveConfigurationProfile,
) -> Result<ConfigurationState> {
    let config = normalize(input.configuration)?;
    let (expected_state, expected_profile) = (
        input.expected_state_revision,
        input.expected_profile_revision,
    );
    let (seen, target) = library
        .read(move |db| {
            let seen = snapshot(db)?;
            revision(expected_state, seen.state.revision)?;
            let target = profile(db, id)?;
            revision(expected_profile, target.revision)?;
            Ok::<_, ConfigurationError>((seen, target))
        })
        .await?;
    let snapshot_changed = value(&target.configuration) != value(&config);
    let current_changed = value(&seen.state.current_configuration) != value(&config);
    if current_changed {
        available(
            changed_resources_with(app, &seen.host, &seen.state.current_configuration, &config)
                .await?,
        )?;
    }
    library
        .write(move |tx| {
            unchanged(tx, &seen)?;
            if snapshot_changed {
                save_profile_configuration(tx, id, &config)?;
            }
            if current_changed {
                write_state(tx, &config, seen.state.active_profile.id)?;
            } else if snapshot_changed {
                bump(tx)?;
            }
            let mut result = state(tx)?;
            result.profile = Some(profile(tx, id)?);
            Ok(result)
        })
        .await
}

pub(crate) async fn delete_profile(
    library: &Store,
    id: Uuid,
    input: DeleteConfigurationProfile,
) -> Result<ConfigurationState> {
    library
        .write(move |tx| {
            let before = state(tx)?;
            revision(input.expected_state_revision, before.revision)?;
            let target = profile(tx, id)?;
            revision(input.expected_profile_revision, target.revision)?;
            if before.active_profile.id == id {
                return Err(ConfigurationError::new(
                    StatusCode::CONFLICT,
                    "active_profile",
                    "Activate another profile before deleting this profile",
                ));
            }
            tx.execute("DELETE FROM configuration_profiles WHERE id = ?1", [Id(id)])?;
            bump(tx)?;
            state(tx)
        })
        .await
}

pub(crate) async fn validate_profile(
    app: &AppState,
    library: &Store,
    id: Uuid,
    input: ValidateConfigurationProfile,
) -> Result<ConfigurationValidation> {
    let (target, host) = library
        .read(move |db| {
            let target = profile(db, id)?;
            revision(input.expected_profile_revision, target.revision)?;
            Ok::<_, ConfigurationError>((target, settings(db)?.0))
        })
        .await?;
    let config = normalize(target.configuration)?;
    let issues = resources_with(app, &host, &config, true, true).await?;
    Ok(ConfigurationValidation {
        valid: issues.is_empty(),
        issues,
    })
}

pub(crate) async fn activate_profile(
    app: &AppState,
    library: &Store,
    id: Uuid,
    input: ActivateConfigurationProfile,
) -> Result<ConfigurationState> {
    let current = normalize(input.current_configuration)?;
    let (expected_state, expected_source, expected_target) = (
        input.expected_state_revision,
        input.expected_source_revision,
        input.expected_target_revision,
    );
    let (seen, target) = library
        .read(move |db| {
            let seen = snapshot(db)?;
            revision(expected_state, seen.state.revision)?;
            revision(expected_source, seen.state.active_profile.revision)?;
            let target = profile(db, id)?;
            revision(expected_target, target.revision)?;
            Ok::<_, ConfigurationError>((seen, target))
        })
        .await?;
    let source = &seen.state.active_profile;
    if id == source.id {
        return Ok(seen.state);
    }
    let config = normalize(target.configuration)?;
    available(resources_with(app, &seen.host, &config, true, true).await?)?;
    let save_source = matches!(input.source_action, ProfileSourceAction::SaveCurrent)
        && value(&source.configuration) != value(&current);
    library
        .write(move |tx| {
            unchanged(tx, &seen)?;
            if save_source {
                save_profile_configuration(tx, seen.state.active_profile.id, &current)?;
            }
            write_state(tx, &config, id)?;
            state(tx)
        })
        .await
}
