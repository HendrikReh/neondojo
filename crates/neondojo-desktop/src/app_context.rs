//! Finder-safe macOS desktop bootstrap and shared [`DesktopAppContext`].
//!
//! Resolves the main library path, `gnubg` executable path (probing
//! standard macOS Homebrew / system directories when launched from Finder with
//! `CWD = /`), and custom BGBlitz theme directories without requiring a terminal
//! shell environment.

use crate::i18n::{LocaleGlobal, current_locale};
use crate::local_state::LocalUiState;
use gpui_kit::{Context, Global};
use neondojo::facade::BackendFacade;
use neondojo::library::OpenError;
use neondojo::runtime::{CoreConfig, CoreRuntime};
use neondojo_board::themes::{BoardThemeConfig, ThemeAtlasCache};
use neondojo_board::{BoardLabels, BoardView};
use neondojo_i18n::{I18n, Locale};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Standard macOS binary search directories probed when launching from Finder
/// (where `PATH` is minimal `/usr/bin:/bin:/usr/sbin:/sbin`).
pub const STANDARD_MACOS_BIN_DIRS: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin"];

/// Persisted Finder-safe desktop bootstrap configuration stored at
/// `~/Library/Application Support/NeonDojo/bootstrap.json`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootstrapConfig {
    /// The main SQLite library file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library_path: Option<PathBuf>,
    /// Only written in bootstrap-local.json. One checkout must not clear
    /// another checkout's startup preference when choosing a library.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    libraries_by_build: BTreeMap<String, PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gnubg_binary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_themes_dir: Option<PathBuf>,
    #[serde(flatten)]
    additional_fields: BTreeMap<String, serde_json::Value>,
}

impl BootstrapConfig {
    /// Default location: `~/Library/Application Support/NeonDojo/bootstrap.json`.
    pub fn default_path() -> PathBuf {
        LocalUiState::app_support_dir().join("bootstrap.json")
    }

    fn read(path: &Path) -> io::Result<Option<Self>> {
        match fs::read(path) {
            Ok(raw) => serde_json::from_slice(&raw)
                .map(Some)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    && fs::symlink_metadata(path)
                        .is_err_and(|error| error.kind() == io::ErrorKind::NotFound) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// Writes `bootstrap.json` atomically (`tmp` → `rename`) with `0600`
    /// owner-only permissions on Unix.
    pub fn save_atomic(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let payload = serde_json::to_vec_pretty(self)
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
        let tmp_name = format!(
            ".{}.{}.tmp",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("bootstrap.json"),
            Uuid::new_v4()
        );
        let tmp_path = path.with_file_name(tmp_name);
        {
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut file = opts.open(&tmp_path)?;
            file.write_all(&payload)?;
            file.sync_all()?;
        }
        fs::rename(&tmp_path, path)
    }
}

static MAIN_LIBRARY: OnceLock<PathBuf> = OnceLock::new();

/// Run this process on the specified main library. Call before startup.
pub fn open_main_library(path: PathBuf) {
    MAIN_LIBRARY.get_or_init(|| path);
}

/// Resolved concrete startup settings ready for [`CoreRuntime::start`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBootstrap {
    /// The selected library, or None while awaiting a file choice.
    pub library: Option<PathBuf>,
    /// A first launch or explicit CLI path may initialize a missing library.
    pub(crate) create_library_if_missing: bool,
    pub gnubg_binary: String,
    pub custom_themes_dir: Option<PathBuf>,
    pub anki_connect_key: Option<String>,
    pub bootstrap_file: PathBuf,
    pub(crate) main_library: Option<PathBuf>,
    pub(crate) local_build: Option<String>,
    pub(crate) recent: Option<PathBuf>,
    pub(crate) remember: bool,
    pub(crate) bootstrap_problem: Option<String>,
}

impl ResolvedBootstrap {
    /// Local runs may read the installed preference for display, but only
    /// write to their own file. A new build always asks again.
    pub(crate) fn for_local_build(mut self, key: String) -> Self {
        self.bootstrap_file.set_file_name("bootstrap-local.json");
        // Errors in the installed preference file do not apply to this path.
        self.bootstrap_problem = None;
        let local = match BootstrapConfig::read(&self.bootstrap_file) {
            Ok(local) => local.unwrap_or_default(),
            Err(error) => {
                self.bootstrap_problem =
                    Some(record_bootstrap_problem(&self.bootstrap_file, &error));
                BootstrapConfig::default()
            }
        };
        self.recent = local.library_path.filter(|p| !p.as_os_str().is_empty());
        self.library = local
            .libraries_by_build
            .get(&key)
            .filter(|path| !path.as_os_str().is_empty())
            .cloned();
        self.remember = self.library.is_some();
        self.local_build = Some(key);
        self.create_library_if_missing = false;
        self
    }

    pub(crate) fn problem_message(&self, locale: Locale) -> Option<String> {
        let reason = self.bootstrap_problem.as_deref()?;
        Some(I18n::format(
            locale,
            "library-file",
            "bootstrapProblem",
            &[
                ("path", self.bootstrap_file.display().to_string().into()),
                ("error", reason.into()),
            ],
        ))
    }

    /// Builds a [`CoreConfig`] from this resolved bootstrap specification.
    pub fn to_core_config(&self) -> anyhow::Result<CoreConfig> {
        let path = self
            .library
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Choose a library file"))?;
        let mut config = if self.create_library_if_missing {
            if MAIN_LIBRARY.get().is_none()
                && let Some(parent) = path.parent()
            {
                fs::create_dir_all(parent)?;
            }
            if !path.try_exists()? {
                CoreConfig::on_library(path.clone())
            } else if MAIN_LIBRARY.get().is_some() {
                CoreConfig::on_existing_library(path.clone())
            } else {
                CoreConfig::on_current_library(path.clone())
            }
        } else {
            CoreConfig::on_current_library(path.clone())
        };
        config.gnubg_binary = self.gnubg_binary.clone();
        let app_support = LocalUiState::app_support_dir();
        let exe = std::env::current_exe().ok();
        let cwd = std::env::current_dir().ok();
        config.assessment_dotenv_paths =
            assessment_dotenv_paths_from(&app_support, exe.as_deref(), cwd.as_deref());
        config.anki_connect_key = self.anki_connect_key.clone();
        Ok(config)
    }

    /// The store this bootstrap opens, as diagnostics name it.
    pub fn storage_mode(&self) -> &'static str {
        match self.library {
            Some(_) => "SQLite library",
            None => "No library selected",
        }
    }

    /// Display the selected library in diagnostics.
    pub fn library_display_path(&self) -> String {
        match &self.library {
            Some(library) => library.display().to_string(),
            None => String::new(),
        }
    }
}

/// Unified ordered `.env` candidate list shared by desktop bootstrap and
/// OpenAI assessment configuration:
/// 1. User Application Support override (`~/Library/Application Support/NeonDojo/.env`)
/// 2. Trimmed explicit bundle pointer (`Contents/Resources/assessment-env-path`)
/// 3. Checkout `.env` when running via `cargo run` from the repository root
///
/// Never inspects `cwd.parent()/.env`.
pub fn dotenv_candidates_from(
    app_support: &Path,
    exe: Option<&Path>,
    cwd: Option<&Path>,
) -> Vec<(PathBuf, bool)> {
    let mut candidates: Vec<(PathBuf, bool)> = Vec::new();
    candidates.push((app_support.join(".env"), false));

    if let Some(exe_path) = exe
        && let Some(bin_dir) = exe_path.parent()
        && bin_dir.ends_with("Contents/MacOS")
        && let Some(contents_dir) = bin_dir.parent()
    {
        let resource = contents_dir.join("Resources/assessment-env-path");
        match fs::read_to_string(&resource) {
            Ok(raw) => {
                let trimmed = raw.trim();
                if !trimmed.is_empty() {
                    let path = PathBuf::from(trimmed);
                    if path.is_absolute() && !candidates.iter().any(|(p, _)| p == &path) {
                        candidates.push((path, true));
                    }
                }
            }
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(
                    "failed to read bundle assessment-env-path {}: {err}",
                    resource.display()
                );
            }
            Err(_) => {}
        }
    }

    if let Some(cwd_path) = cwd
        && cwd_path
            .join("crates/neondojo-desktop/Cargo.toml")
            .is_file()
    {
        let repo_env = cwd_path.join(".env");
        if !candidates.iter().any(|(p, _)| p == &repo_env) {
            candidates.push((repo_env, false));
        }
    }

    candidates
}

fn assessment_dotenv_paths_from(
    app_support: &Path,
    exe: Option<&Path>,
    cwd: Option<&Path>,
) -> Vec<PathBuf> {
    let candidates = dotenv_candidates_from(app_support, exe, cwd);
    let mut paths: Vec<PathBuf> = candidates
        .iter()
        .filter(|(path, _)| path.is_file())
        .map(|(path, _)| path.clone())
        .collect();
    if paths.is_empty()
        && let Some(fallback) = candidates
            .into_iter()
            .find_map(|(path, explicit)| explicit.then_some(path))
            .or_else(|| {
                cwd.filter(|c| c.join("crates/neondojo-desktop/Cargo.toml").is_file())
                    .map(|c| c.join(".env"))
            })
    {
        paths.push(fallback);
    }
    paths
}

/// Why a library file could not be opened, in `locale`.
pub fn library_error_message(locale: Locale, error: &OpenError) -> String {
    use neondojo_i18n::Param;
    let path = |path: &Path| Param::from(path.display().to_string());
    match error {
        OpenError::Missing { path: library } => I18n::format(
            locale,
            "library-file",
            "missing",
            &[("path", path(library))],
        ),
        OpenError::AlreadyExists { path: library } => {
            I18n::format(locale, "library-file", "exists", &[("path", path(library))])
        }
        OpenError::AlreadyOpen { path: library } => I18n::format(
            locale,
            "library-file",
            "alreadyOpen",
            &[("path", path(library))],
        ),
        OpenError::NetworkVolume { folder } => I18n::format(
            locale,
            "library-file",
            "networkVolume",
            &[("folder", path(folder))],
        ),
        OpenError::NotALibrary => I18n::t(locale, "library-file", "notALibrary").to_owned(),
        OpenError::UpgradeRequired { found, supported } => I18n::format(
            locale,
            "library-file",
            "upgradeWarning",
            &[
                ("found", Param::from(*found)),
                ("supported", Param::from(*supported)),
            ],
        ),
        OpenError::Newer { found, supported } => I18n::format(
            locale,
            "library-file",
            "newer",
            &[
                ("found", Param::from(*found)),
                ("supported", Param::from(*supported)),
            ],
        ),
        OpenError::Unsupported => I18n::t(locale, "library-file", "unsupported").to_owned(),
        OpenError::OtherDraft { differences } => I18n::format(
            locale,
            "library-file",
            "otherDraft",
            &[("differences", Param::from(differences.as_str()))],
        ),
        OpenError::SchemaMismatch { differences } => I18n::format(
            locale,
            "library-file",
            "schemaMismatch",
            &[("differences", Param::from(differences.as_str()))],
        ),
        OpenError::NoWal => I18n::t(locale, "library-file", "noWal").to_owned(),
    }
}

/// Parses a single `KEY=VALUE` entry from `.env` content via `dotenvy`.
pub fn parse_dotenv_value(content: &str, key: &str) -> Option<String> {
    let iter = dotenvy::from_read_iter(content.as_bytes());
    for entry in iter.flatten() {
        let (k, v) = entry;
        if k == key && !v.trim().is_empty() {
            return Some(v);
        }
    }
    None
}

fn find_dotenv_value_from(
    key: &str,
    app_support: &Path,
    exe: Option<&Path>,
    cwd: Option<&Path>,
) -> Option<String> {
    for (path, explicit) in dotenv_candidates_from(app_support, exe, cwd) {
        match dotenvy::from_path_iter(&path) {
            Ok(iter) => {
                for item in iter {
                    match item {
                        Ok((k, v)) if k == key && !v.trim().is_empty() => return Some(v),
                        Ok(_) => {}
                        Err(err) => {
                            tracing::warn!("invalid .env entry in {}: {err}", path.display());
                        }
                    }
                }
            }
            Err(dotenvy::Error::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => {
                if explicit {
                    tracing::warn!(
                        "configured assessment-env-path {} was not found",
                        path.display()
                    );
                }
            }
            Err(err) => {
                tracing::warn!("failed to read .env at {}: {err}", path.display());
            }
        }
    }
    None
}

fn find_dotenv_value(key: &str) -> Option<String> {
    let app_support = LocalUiState::app_support_dir();
    let exe = std::env::current_exe().ok();
    let cwd = std::env::current_dir().ok();
    find_dotenv_value_from(key, &app_support, exe.as_deref(), cwd.as_deref())
}

/// Probes candidate directories (e.g. `/opt/homebrew/bin`, `/usr/local/bin`,
/// `$HOME/.local/bin`) for an executable named `gnubg`.
pub fn probe_gnubg_in_dirs(dirs: &[PathBuf]) -> Option<String> {
    for dir in dirs {
        let candidate = dir.join("gnubg");
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

fn default_gnubg_probe_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = STANDARD_MACOS_BIN_DIRS.iter().map(PathBuf::from).collect();
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".local").join("bin"));
    }
    dirs
}

/// Resolves Finder-safe desktop bootstrap settings from env vars, `bootstrap.json`,
/// `.env` fallbacks, and standard macOS binary directories.
pub fn resolve_bootstrap_config() -> ResolvedBootstrap {
    let bootstrap_file = BootstrapConfig::default_path();
    let bootstrap = resolve_bootstrap_from_path(&bootstrap_file, &default_gnubg_probe_dirs());
    if MAIN_LIBRARY.get().is_some() {
        return bootstrap;
    }
    let exe = std::env::current_exe().unwrap_or_default();
    if installed_executable(&exe, dirs::home_dir().as_deref()) {
        return bootstrap;
    }
    // A rebuild can have the same commit, including uncommitted changes.
    let stamp = fs::metadata(&exe)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|mtime| mtime.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|time| time.as_nanos())
        .unwrap_or_default();
    let commit = neondojo::api::version_info().commit;
    bootstrap.for_local_build(format!("{}@{commit}-{stamp}", exe.display()))
}

fn installed_executable(exe: &Path, home: Option<&Path>) -> bool {
    let Some(folder) = exe.ancestors().nth(4) else {
        return false;
    };
    exe.ends_with("Contents/MacOS/neondojo-desktop")
        && (folder == Path::new("/Applications")
            || home.is_some_and(|home| folder == home.join("Applications")))
}

pub fn resolve_bootstrap_from_path(
    bootstrap_file: &Path,
    probe_dirs: &[PathBuf],
) -> ResolvedBootstrap {
    let env_var = |key: &str| std::env::var(key).ok().filter(|s| !s.trim().is_empty());
    resolve_bootstrap_with_lookups(bootstrap_file, probe_dirs, env_var, find_dotenv_value)
}

fn resolve_bootstrap_with_lookups(
    bootstrap_file: &Path,
    probe_dirs: &[PathBuf],
    env_lookup: impl Fn(&str) -> Option<String>,
    dotenv_lookup: impl Fn(&str) -> Option<String>,
) -> ResolvedBootstrap {
    let (file_cfg, missing_bootstrap, bootstrap_problem) =
        match BootstrapConfig::read(bootstrap_file) {
            Ok(Some(file_cfg)) => (file_cfg, false, None),
            Ok(None) => (BootstrapConfig::default(), true, None),
            Err(error) => (
                BootstrapConfig::default(),
                false,
                Some(record_bootstrap_problem(bootstrap_file, &error)),
            ),
        };

    let gnubg_binary = env_lookup("GNUBG_BIN")
        .or_else(|| {
            file_cfg
                .gnubg_binary
                .clone()
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| dotenv_lookup("GNUBG_BIN"))
        .or_else(|| probe_gnubg_in_dirs(probe_dirs))
        .unwrap_or_else(|| "gnubg".to_string());

    let anki_connect_key = env_lookup("NEONDOJO_ANKI_CONNECT_KEY")
        .or_else(|| dotenv_lookup("NEONDOJO_ANKI_CONNECT_KEY"));

    let custom_themes_dir = file_cfg
        .custom_themes_dir
        .or_else(|| bootstrap_file.parent().map(|dir| dir.join("themes")));

    let directory = bootstrap_file.parent().unwrap_or_else(|| Path::new("."));
    let saved = file_cfg
        .library_path
        .filter(|path| !path.as_os_str().is_empty());
    let selected = MAIN_LIBRARY.get().cloned().or_else(|| saved.clone());
    let default_library = directory.join(crate::library_file::DEFAULT_FILE_NAME);
    // Without a saved path, let an existing installation choose its library.
    let library = selected.or_else(|| {
        let use_default = missing_bootstrap
            && (default_library.is_file() || !directory.join("ui-state.json").exists());
        use_default.then_some(default_library)
    });
    ResolvedBootstrap {
        create_library_if_missing: MAIN_LIBRARY.get().is_some()
            || (saved.is_none() && library.is_some()),
        main_library: saved.or_else(|| library.clone()),
        local_build: None,
        recent: None,
        remember: false,
        library,
        gnubg_binary,
        custom_themes_dir,
        anki_connect_key,
        bootstrap_file: bootstrap_file.to_path_buf(),
        bootstrap_problem,
    }
}

fn record_bootstrap_problem(path: &Path, error: &io::Error) -> String {
    let reason = crate::diagnostics::redact_uri_passwords(&error.to_string());
    tracing::warn!(path = %path.display(), %reason, "Could not read the desktop bootstrap configuration");
    reason
}

/// Lifecycle state of the in-process [`CoreRuntime`] backend.
#[derive(Clone)]
pub enum BackendConnectionState {
    /// Not started (e.g. headless tests).
    Idle,
    /// Opening the library and checking its schema.
    Connecting,
    /// Ready with a live in-process [`BackendFacade`] and supervised [`CoreRuntime`].
    Connected {
        runtime: Arc<CoreRuntime>,
        facade: Box<BackendFacade>,
    },
    /// Database unreachable or initialization failed; surfaces a retry/configure UI.
    Failed {
        library_path: String,
        message: String,
        /// Why the library file could not be opened, when that was the cause.
        library_error: Option<OpenError>,
    },
}

impl BackendConnectionState {
    pub fn facade(&self) -> Option<&BackendFacade> {
        match self {
            Self::Connected { facade, .. } => Some(facade.as_ref()),
            _ => None,
        }
    }

    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected { .. })
    }

    pub fn is_connecting(&self) -> bool {
        matches!(self, Self::Connecting)
    }

    pub fn failure(&self) -> Option<(&str, &str)> {
        match self {
            Self::Failed {
                library_path,
                message,
                ..
            } => Some((library_path.as_str(), message.as_str())),
            _ => None,
        }
    }
}

const SELF_RESTORE_DEDUP_WINDOW: Duration = Duration::from_secs(5);

#[derive(Debug, Default)]
struct RestoreSyncInner {
    in_flight: usize,
    observed_during_in_flight: bool,
    pending_self_until: Option<Instant>,
    restore_epoch: u64,
}

/// Coordinates in-app backup restores with `subscribe_database_restores()`
/// notifications so out-of-band restores reset the shell while in-app restores
/// never double-reset.
#[derive(Debug, Default)]
pub struct RestoreSyncState {
    inner: Mutex<RestoreSyncInner>,
}

/// RAII guard tracking an active in-app `restore_backup_path` call.
pub struct InAppRestoreGuard {
    state: Arc<RestoreSyncState>,
    finished: bool,
}

impl RestoreSyncState {
    pub fn begin_in_app_restore(self: &Arc<Self>) -> InAppRestoreGuard {
        if let Ok(mut guard) = self.inner.lock() {
            guard.in_flight += 1;
        }
        InAppRestoreGuard {
            state: Arc::clone(self),
            finished: false,
        }
    }

    /// Marks an in-app restore as completed so a matching PG `NOTIFY` arriving
    /// shortly afterward is deduplicated instead of triggering a second reset.
    pub fn mark_self_restore_completed(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.restore_epoch = guard.restore_epoch.wrapping_add(1);
            guard.pending_self_until = Some(Instant::now() + SELF_RESTORE_DEDUP_WINDOW);
        }
    }

    /// Evaluates an incoming `subscribe_database_restores()` notification.
    ///
    /// Returns `true` only for out-of-band restores that should trigger
    /// `AppShell::trigger_app_reset("backup_restore")`.
    pub fn should_trigger_out_of_band_reset(&self) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return true;
        };
        if guard.in_flight > 0 {
            guard.observed_during_in_flight = true;
            return false;
        }
        if let Some(deadline) = guard.pending_self_until {
            if Instant::now() <= deadline {
                guard.pending_self_until = None;
                return false;
            }
            guard.pending_self_until = None;
        }
        guard.restore_epoch = guard.restore_epoch.wrapping_add(1);
        true
    }

    pub fn restore_epoch(&self) -> u64 {
        self.inner
            .lock()
            .map(|guard| guard.restore_epoch)
            .unwrap_or(0)
    }

    fn complete_in_app_restore(&self, succeeded: bool) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return succeeded;
        };
        guard.in_flight = guard.in_flight.saturating_sub(1);
        let observed = std::mem::take(&mut guard.observed_during_in_flight);
        if succeeded {
            guard.restore_epoch = guard.restore_epoch.wrapping_add(1);
            guard.pending_self_until = if observed {
                None
            } else {
                Some(Instant::now() + SELF_RESTORE_DEDUP_WINDOW)
            };
            true
        } else {
            if observed {
                guard.restore_epoch = guard.restore_epoch.wrapping_add(1);
            }
            observed
        }
    }
}

impl InAppRestoreGuard {
    /// Finishes the in-app restore and returns `true` when the caller should
    /// trigger an app reset (either because restore succeeded or because a DB
    /// restore notification arrived while it was running).
    pub fn finish(mut self, succeeded: bool) -> bool {
        self.finished = true;
        self.state.complete_in_app_restore(succeeded)
    }
}

impl Drop for InAppRestoreGuard {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.state.complete_in_app_restore(false);
        }
    }
}

/// Shared desktop application services stored as a GPUI [`Global`].
#[derive(Clone)]
pub struct DesktopAppContext {
    pub bootstrap: ResolvedBootstrap,
    pub connection: BackendConnectionState,
    pub board_atlas: Arc<Mutex<ThemeAtlasCache>>,
    pub board_config: BoardThemeConfig,
    pub reset_generation: u64,
    pub restore_sync: Arc<RestoreSyncState>,
    /// Whether the user has completed the mandatory startup profile picker for
    /// the current connected library session.
    pub startup_profile_confirmed: bool,
}

impl Global for DesktopAppContext {}

#[derive(Clone, Copy, PartialEq, Default)]
pub(crate) struct AnalysisThresholds(pub neondojo::configuration::ErrorThresholds);
impl Global for AnalysisThresholds {}

impl AnalysisThresholds {
    pub fn publish(value: neondojo::configuration::ErrorThresholds, cx: &mut gpui_kit::App) {
        if cx.try_global::<Self>().copied().unwrap_or_default().0 != value {
            cx.set_global(Self(value));
        }
    }
}

#[derive(Clone, PartialEq, Default)]
pub(crate) struct RatingPreference(pub neondojo::configuration::PrMethod);
impl Global for RatingPreference {}

impl RatingPreference {
    pub fn publish(value: &neondojo::configuration::PrMethod, cx: &mut gpui_kit::App) {
        if &cx.try_global::<Self>().cloned().unwrap_or_default().0 != value {
            cx.set_global(Self(value.clone()));
        }
    }
}

impl DesktopAppContext {
    pub fn new(bootstrap: ResolvedBootstrap) -> Self {
        let themes_dir = bootstrap.custom_themes_dir.clone();
        Self {
            bootstrap,
            connection: BackendConnectionState::Idle,
            board_atlas: Arc::new(Mutex::new(ThemeAtlasCache::new(themes_dir, 4))),
            board_config: BoardThemeConfig::default(),
            reset_generation: 0,
            restore_sync: Arc::new(RestoreSyncState::default()),
            startup_profile_confirmed: false,
        }
    }

    pub fn with_facade(mut self, runtime: Arc<CoreRuntime>, facade: BackendFacade) -> Self {
        self.connection = BackendConnectionState::Connected {
            runtime,
            facade: Box::new(facade),
        };
        self
    }

    pub fn facade(&self) -> Option<BackendFacade> {
        self.connection.facade().cloned()
    }

    pub fn set_connecting(&mut self) {
        self.startup_profile_confirmed = false;
        self.connection = BackendConnectionState::Connecting;
    }

    /// Transitions to [`BackendConnectionState::Connecting`] and returns any
    /// previously connected [`CoreRuntime`] so the caller can shut it down
    /// cleanly before starting a replacement runtime.
    pub fn take_runtime_for_connecting(&mut self) -> Option<Arc<CoreRuntime>> {
        self.startup_profile_confirmed = false;
        match std::mem::replace(&mut self.connection, BackendConnectionState::Connecting) {
            BackendConnectionState::Connected { runtime, .. } => Some(runtime),
            _ => None,
        }
    }

    /// Transitions to [`BackendConnectionState::Idle`] and returns any
    /// connected [`CoreRuntime`] for graceful shutdown on application quit.
    pub fn take_runtime_for_shutdown(&mut self) -> Option<Arc<CoreRuntime>> {
        self.startup_profile_confirmed = false;
        match std::mem::replace(&mut self.connection, BackendConnectionState::Idle) {
            BackendConnectionState::Connected { runtime, .. } => Some(runtime),
            _ => None,
        }
    }

    pub fn set_connected(&mut self, runtime: Arc<CoreRuntime>, facade: BackendFacade) {
        self.connection = BackendConnectionState::Connected {
            runtime,
            facade: Box::new(facade),
        };
    }

    pub fn set_failed(&mut self, message: impl Into<String>) {
        self.startup_profile_confirmed = false;
        self.connection = BackendConnectionState::Failed {
            library_path: self.bootstrap.library_display_path(),
            message: message.into(),
            library_error: None,
        };
    }

    /// Record a failed start, keeping why a library file could not be opened.
    pub fn set_failed_error(&mut self, error: &anyhow::Error) {
        self.startup_profile_confirmed = false;
        self.connection = BackendConnectionState::Failed {
            library_path: self.bootstrap.library_display_path(),
            message: crate::diagnostics::redact_uri_passwords(&format!("{error:#}")),
            library_error: error.downcast_ref::<OpenError>().cloned(),
        };
    }

    /// Remember the default after its first successful open, so a missing library
    /// on a subsequent launch is reported instead of silently recreated.
    pub(crate) fn remember_default_library(&mut self) -> std::io::Result<()> {
        if MAIN_LIBRARY.get().is_none()
            && self.bootstrap.create_library_if_missing
            && let Some(library) = self.bootstrap.library.clone()
        {
            self.update_library_path(library)?;
        }
        Ok(())
    }

    fn read_bootstrap_for_selection(&mut self) -> io::Result<BootstrapConfig> {
        let path = &self.bootstrap.bootstrap_file;
        match BootstrapConfig::read(path) {
            Ok(config) => {
                self.bootstrap.bootstrap_problem = None;
                Ok(config.unwrap_or_default())
            }
            Err(error) => {
                self.bootstrap.bootstrap_problem = Some(record_bootstrap_problem(path, &error));
                Err(error)
            }
        }
    }

    pub(crate) fn can_select_library(&mut self) -> bool {
        match self.read_bootstrap_for_selection() {
            Ok(_) => true,
            Err(error) => error.kind() == io::ErrorKind::InvalidData,
        }
    }

    /// A malformed preferences file must survive recovery. Only an explicit
    /// picker choice may open a library for this session without persisting it.
    pub(crate) fn select_library(&mut self, library: PathBuf) -> io::Result<()> {
        match self.update_library_path(library.clone()) {
            Err(error)
                if error.kind() == io::ErrorKind::InvalidData
                    && self.bootstrap.bootstrap_problem.is_some() =>
            {
                self.bootstrap.library = Some(library);
                self.bootstrap.create_library_if_missing = false;
                Ok(())
            }
            result => result,
        }
    }

    /// Save a selected library for subsequent Finder launches.
    pub fn update_library_path(&mut self, library: PathBuf) -> io::Result<()> {
        let mut cfg = self.read_bootstrap_for_selection()?;
        cfg.library_path = Some(library.clone());
        if let Some(key) = &self.bootstrap.local_build {
            if self.bootstrap.remember {
                cfg.libraries_by_build.insert(key.clone(), library.clone());
            } else {
                cfg.libraries_by_build.remove(key);
            }
        }
        if MAIN_LIBRARY.get().is_none() {
            cfg.save_atomic(&self.bootstrap.bootstrap_file)?;
            if self.bootstrap.local_build.is_some() {
                self.bootstrap.recent = Some(library.clone());
            } else {
                self.bootstrap.main_library = Some(library.clone());
            }
        }
        self.bootstrap.library = Some(library);
        self.bootstrap.create_library_if_missing = false;
        Ok(())
    }
}

/// Gracefully shuts down a [`CoreRuntime`] (draining workers and reaping engine
/// sidecar PIDs) when this handle is the last owner, or cancels its shutdown
/// token if another clone is still dropping.
pub(crate) async fn shutdown_core_runtime(runtime: Arc<CoreRuntime>) {
    match Arc::try_unwrap(runtime) {
        Ok(rt) => {
            if let Err(err) =
                tokio::time::timeout(std::time::Duration::from_secs(5), rt.shutdown()).await
            {
                tracing::warn!("CoreRuntime shutdown timed out: {err}");
            }
        }
        Err(rt) => {
            rt.shutdown_token().cancel();
        }
    }
}

/// Builds localized [`BoardLabels`] for [`BoardView`] player bars.
pub fn localized_board_labels(locale: Locale) -> BoardLabels {
    BoardLabels {
        locale,
        pips: I18n::t(locale, "app", "board.pips").into(),
        off: I18n::t(locale, "app", "board.off").into(),
        crawford: I18n::t(locale, "app", "board.crawford").into(),
    }
}

/// Attaches localized board labels (pip counts, borne-off, Crawford) to a
/// [`BoardView`] and keeps them synchronized when the desktop locale changes.
pub(crate) fn bind_localized_board_labels(board: &mut BoardView, cx: &mut Context<BoardView>) {
    board.set_labels(localized_board_labels(current_locale(cx)), cx);
    cx.observe_global::<LocaleGlobal>(|board, cx| {
        board.set_labels(localized_board_labels(current_locale(cx)), cx);
    })
    .detach();
}

/// Creates a board that follows the applied desktop artwork and active language,
/// including in dialogs.
pub(crate) fn themed_board(
    id: impl Into<gpui_kit::ElementId>,
    cx: &mut Context<BoardView>,
) -> BoardView {
    let desktop = cx.try_global::<DesktopAppContext>();
    let atlas = desktop
        .map(|ctx| Arc::clone(&ctx.board_atlas))
        .unwrap_or_else(|| Arc::new(Mutex::new(ThemeAtlasCache::default())));
    let mut config = desktop
        .map(|ctx| ctx.board_config.clone())
        .unwrap_or_else(|| {
            let defaults = BoardThemeConfig::default();
            cx.try_global::<LocalUiState>()
                .map_or(defaults.clone(), |state| BoardThemeConfig {
                    board_theme: state.board_theme.clone(),
                    move_preview_arrow_color: state.move_preview_arrow_color.clone(),
                    move_preview_arrow_opacity: state.move_preview_arrow_opacity,
                    ..defaults
                })
        });
    let mut board = BoardView::new(id, atlas);
    board.set_theme_config(config.clone(), cx);
    bind_localized_board_labels(&mut board, cx);
    cx.observe_global::<DesktopAppContext>(move |board, cx| {
        if let Some(desktop) = cx.try_global::<DesktopAppContext>()
            && desktop.board_config != config
        {
            config = desktop.board_config.clone();
            board.set_theme_config(config.clone(), cx);
        }
    })
    .detach();
    board
}

/// A deliberately closed library for offline workspace and failure-path tests.
#[cfg(test)]
pub(crate) fn closed_test_facade(cx: &gpui_kit::App) -> BackendFacade {
    crate::tokio_bridge::TokioBridge::handle(cx).block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let library = neondojo::library::Library::create_new(temp.path().join("test.sqlite3"))
            .await
            .unwrap();
        let state = neondojo::api::AppState::on_library(
            library.clone(),
            neondojo::engine::Engine::new("unused".into()),
            neondojo::match_assessment::AssessmentProvider::unavailable(),
            None,
        )
        .await
        .unwrap();
        library.close().await.unwrap();
        BackendFacade::new(state)
    })
}

/// Connects a backend whose Tokio runtime has already shut down, so every task a view starts
/// ends with `TaskInterrupted`. Call it after `configure_app`.
#[cfg(test)]
pub(crate) fn connect_interrupted_test_backend(cx: &mut gpui_kit::App) -> BackendFacade {
    use crate::tokio_bridge::TokioBridge;
    use gpui_kit::BorrowAppContext;

    cx.background_executor().allow_parking();
    TokioBridge::init(cx).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let config = CoreConfig::on_library(dir.path().join("interrupted.sqlite3"));
    let runtime = TokioBridge::handle(cx)
        .block_on(CoreRuntime::start(config))
        .unwrap();
    let facade = runtime.facade();
    cx.update_global::<DesktopAppContext, _>(|context, _| {
        context.set_connected(Arc::new(runtime), facade.clone());
    });
    TokioBridge::use_shutdown_runtime_for_test(cx);
    facade
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn finder_launch_uses_user_settings_after_moving_a_new_bundle() {
        let dir = tempdir().unwrap();
        let support = dir.path().join("Library/Application Support/NeonDojo");
        fs::create_dir_all(&support).unwrap();
        let user_env = support.join(".env");
        fs::write(
            &user_env,
            "NEONDOJO_ASSESSMENT_MODEL=user-model\nGNUBG_BIN=/custom/gnubg\n",
        )
        .unwrap();

        for install_dir in ["build output", "Applications"] {
            let contents = dir.path().join(install_dir).join("NeonDojo.app/Contents");
            fs::create_dir_all(contents.join("Resources")).unwrap();
            let exe = contents.join("MacOS/neondojo-desktop");
            let cwd = Some(Path::new("/"));
            assert_eq!(
                assessment_dotenv_paths_from(&support, Some(&exe), cwd).as_slice(),
                std::slice::from_ref(&user_env)
            );
            assert_eq!(
                find_dotenv_value_from("GNUBG_BIN", &support, Some(&exe), cwd).as_deref(),
                Some("/custom/gnubg")
            );
        }
    }

    #[test]
    fn finder_bundle_locates_trimmed_assessment_env_and_prefers_app_support_dotenv() {
        let dir = tempdir().unwrap();
        let app_support = dir.path().join("AppSupport");
        let dotenv = dir.path().join("NeonDojo checkout/.env");
        let contents = dir.path().join("Applications/NeonDojo.app/Contents");
        fs::create_dir_all(contents.join("Resources")).unwrap();
        // Trailing newline/whitespace in assessment-env-path must be trimmed.
        fs::write(
            contents.join("Resources/assessment-env-path"),
            format!("  {}\n", dotenv.to_str().unwrap()),
        )
        .unwrap();
        let exe = contents.join("MacOS/neondojo-desktop");
        assert_eq!(
            assessment_dotenv_paths_from(&app_support, Some(&exe), Some(Path::new("/"))),
            vec![dotenv.clone()]
        );

        // When both AppSupport/.env and the bundle-pointed .env exist, both are
        // returned in priority order (AppSupport first) so keys merge instead of
        // stopping at the first existing file.
        fs::create_dir_all(&app_support).unwrap();
        fs::create_dir_all(dotenv.parent().unwrap()).unwrap();
        let app_support_env = app_support.join(".env");
        fs::write(&app_support_env, "OPENAI_API_KEY=sk-user-support\n").unwrap();
        fs::write(&dotenv, "NEONDOJO_ASSESSMENT_MODEL=fallback-model\n").unwrap();
        assert_eq!(
            assessment_dotenv_paths_from(&app_support, Some(&exe), Some(Path::new("/"))),
            vec![app_support_env, dotenv]
        );
        assert_eq!(
            find_dotenv_value_from(
                "OPENAI_API_KEY",
                &app_support,
                Some(&exe),
                Some(Path::new("/")),
            )
            .as_deref(),
            Some("sk-user-support")
        );
        assert_eq!(
            find_dotenv_value_from(
                "NEONDOJO_ASSESSMENT_MODEL",
                &app_support,
                Some(&exe),
                Some(Path::new("/")),
            )
            .as_deref(),
            Some("fallback-model")
        );

        // cwd.parent()/.env must never be consulted.
        let parent_dir = dir.path().join("parent_isolation");
        let child_dir = parent_dir.join("child");
        fs::create_dir_all(&child_dir).unwrap();
        fs::write(parent_dir.join(".env"), "SECRET_LEAK=from-parent\n").unwrap();
        assert_eq!(
            find_dotenv_value_from(
                "SECRET_LEAK",
                &dir.path().join("empty_as"),
                None,
                Some(&child_dir)
            ),
            None
        );
    }

    #[test]
    fn parses_dotenv_lines_with_quotes_and_comments() {
        let env = r#"
            # Comment line
            export EXAMPLE_PATH="/some path/python"
            GNUBG_BIN='/opt/homebrew/bin/gnubg'
            PLAIN=hello # trailing comment
        "#;
        assert_eq!(
            parse_dotenv_value(env, "EXAMPLE_PATH").as_deref(),
            Some("/some path/python")
        );
        assert_eq!(
            parse_dotenv_value(env, "GNUBG_BIN").as_deref(),
            Some("/opt/homebrew/bin/gnubg")
        );
        assert_eq!(parse_dotenv_value(env, "PLAIN").as_deref(), Some("hello"));
    }

    #[test]
    fn probes_gnubg_and_persists_bootstrap_config_atomically() {
        let dir = tempdir().expect("temp dir");
        let bin_dir = dir.path().join("bin");
        fs::create_dir_all(&bin_dir).unwrap();
        let fake_gnubg = bin_dir.join("gnubg");
        fs::write(&fake_gnubg, b"#!/bin/sh\n").unwrap();

        let found = probe_gnubg_in_dirs(&[dir.path().join("missing"), bin_dir]);
        assert_eq!(
            found.as_deref(),
            Some(fake_gnubg.to_string_lossy().as_ref())
        );

        let cfg_path = dir.path().join("bootstrap.json");
        let cfg = BootstrapConfig {
            library_path: None,
            gnubg_binary: Some("/opt/homebrew/bin/gnubg".into()),
            custom_themes_dir: Some(dir.path().join("themes")),
            ..BootstrapConfig::default()
        };
        cfg.save_atomic(&cfg_path).unwrap();
        let loaded = BootstrapConfig::read(&cfg_path).unwrap().unwrap();
        assert_eq!(loaded, cfg);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&cfg_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(
                mode, 0o600,
                "bootstrap.json must be written with mode 0600, got {mode:o}"
            );
        }
    }

    #[test]
    fn bootstrap_selection_preserves_malformed_files_and_forward_fields() {
        let directory = tempdir().unwrap();
        let config_path = directory.path().join("bootstrap.json");
        let library = directory.path().join("chosen.sqlite3");
        let malformed = br#"{"gnubg_binary": "/opt/homebrew/bin/gnubg",}"#;
        fs::write(&config_path, malformed).unwrap();

        let mut context = DesktopAppContext::new(resolve_bootstrap_with_lookups(
            &config_path,
            &[],
            |_| None,
            |_| None,
        ));
        assert!(context.bootstrap.library.is_none());
        let error = context.update_library_path(library.clone()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert!(context.bootstrap.library.is_none());
        assert!(context.can_select_library());
        context.select_library(library.clone()).unwrap();
        assert_eq!(context.bootstrap.library.as_ref(), Some(&library));
        assert!(!context.bootstrap.create_library_if_missing);
        assert!(context.bootstrap.bootstrap_problem.is_some());
        assert_eq!(fs::read(&config_path).unwrap(), malformed);

        fs::write(
            &config_path,
            br#"{
            "gnubg_binary": "/opt/homebrew/bin/gnubg",
            "future_option": {"enabled": true}
        }"#,
        )
        .unwrap();
        context.update_library_path(library.clone()).unwrap();
        assert_eq!(context.bootstrap.library.as_ref(), Some(&library));
        let stored: serde_json::Value =
            serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
        assert_eq!(stored["gnubg_binary"], "/opt/homebrew/bin/gnubg");
        assert_eq!(
            stored["future_option"],
            serde_json::json!({"enabled": true})
        );
    }

    #[test]
    fn selector_identifies_the_running_bundle_even_after_copying_a_local_build() {
        let home = Path::new("/Users/example");
        let binary = Path::new("NeonDojo.app/Contents/MacOS/neondojo-desktop");
        assert!(installed_executable(
            &Path::new("/Applications").join(binary),
            Some(home)
        ));
        assert!(installed_executable(
            &home.join("Applications").join(binary),
            Some(home)
        ));
        assert!(!installed_executable(
            &home.join("target/local-desktop").join(binary),
            Some(home)
        ));
        assert!(!installed_executable(
            Path::new("/tmp/target/debug/neondojo-desktop"),
            Some(home)
        ));
    }

    #[test]
    fn selector_local_launch_keeps_the_installed_default_and_remembers_only_this_build() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("bootstrap.json");
        let main = dir.path().join("my-library.sqlite3");
        let dev = dir.path().join("development.sqlite3");
        BootstrapConfig {
            library_path: Some(main.clone()),
            ..Default::default()
        }
        .save_atomic(&file)
        .unwrap();
        let original = fs::read(&file).unwrap();
        let launch =
            |key: &str| resolve_bootstrap_from_path(&file, &[]).for_local_build(key.to_string());
        let mut ctx = DesktopAppContext::new(launch("first"));
        assert_eq!(ctx.bootstrap.library, None);
        assert_eq!(ctx.bootstrap.main_library, Some(main.clone()));
        ctx.bootstrap.remember = true;
        ctx.select_library(dev.clone()).unwrap();
        assert_eq!(launch("first").library, Some(dev.clone()));
        assert_eq!(launch("second").library, None);
        let other_path = dir.path().join("experiment.sqlite3");
        let mut other = DesktopAppContext::new(launch("second"));
        other.bootstrap.remember = true;
        other.select_library(other_path.clone()).unwrap();
        assert_eq!(launch("first").library, Some(dev.clone()));
        assert_eq!(launch("second").library, Some(other_path.clone()));
        ctx.bootstrap.remember = false;
        ctx.select_library(dev).unwrap();
        assert_eq!(launch("first").library, None);
        assert_eq!(launch("second").library, Some(other_path));
        assert_eq!(fs::read(&file).unwrap(), original);
        assert_eq!(resolve_bootstrap_from_path(&file, &[]).library, Some(main));
    }

    #[test]
    fn bootstrap_opens_the_library_it_names() {
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("bootstrap.json");
        let resolve = || resolve_bootstrap_with_lookups(&cfg_path, &[], |_| None, |_| None);
        let fresh = resolve();
        let library = dir.path().join("library.sqlite3");
        assert_eq!(fresh.library.as_ref(), Some(&library));
        assert!(fresh.create_library_if_missing);
        assert!(matches!(
            fresh.to_core_config().unwrap().storage,
            neondojo::runtime::Storage::Library(_)
        ));
        fs::write(dir.path().join("ui-state.json"), "{}").unwrap();
        assert_eq!(resolve().library, None);
        assert!(resolve().to_core_config().is_err());
        let mut cfg = BootstrapConfig {
            library_path: Some(library.clone()),
            ..BootstrapConfig::default()
        };
        cfg.save_atomic(&cfg_path).unwrap();
        let resolved = resolve_bootstrap_from_path(&cfg_path, &[]);
        assert_eq!(resolved.library.as_deref(), Some(library.as_path()));
        assert_eq!(resolved.storage_mode(), "SQLite library");
        assert_eq!(
            resolved.library_display_path(),
            library.display().to_string()
        );
        let config = resolved.to_core_config().unwrap();
        assert!(
            matches!(&config.storage, neondojo::runtime::Storage::CurrentLibrary(path) if path == &library)
        );
        // Settings without a selected file prompt for a library.
        cfg.library_path = Some(PathBuf::new());
        cfg.save_atomic(&cfg_path).unwrap();
        assert_eq!(resolve().library, None);
    }

    #[tokio::test]
    async fn a_missing_default_library_is_not_recreated_after_first_launch() {
        let dir = tempdir().unwrap();
        let config_path = dir.path().join("support/bootstrap.json");
        let resolve = || resolve_bootstrap_with_lookups(&config_path, &[], |_| None, |_| None);
        let mut ctx = DesktopAppContext::new(resolve());
        let path = ctx.bootstrap.library.clone().unwrap();
        let runtime = CoreRuntime::start(ctx.bootstrap.to_core_config().unwrap())
            .await
            .unwrap();
        ctx.remember_default_library().unwrap();
        runtime.shutdown().await.unwrap();
        assert_eq!(
            BootstrapConfig::read(&config_path)
                .unwrap()
                .unwrap()
                .library_path
                .as_ref(),
            Some(&path)
        );
        std::fs::rename(&path, dir.path().join("moved.sqlite3")).unwrap();
        let restart = CoreRuntime::start(resolve().to_core_config().unwrap()).await;
        assert!(restart.is_err());
        assert!(!path.exists());
    }

    #[test]
    fn library_errors_read_in_each_language() {
        let path = PathBuf::from("/Volumes/Share/library.sqlite3");
        let cases = [
            (
                OpenError::AlreadyOpen { path: path.clone() },
                "The library /Volumes/Share/library.sqlite3 is already open in another NeonDojo \
                 window or process.",
                "Die Bibliothek /Volumes/Share/library.sqlite3 ist bereits in einem anderen \
                 NeonDojo-Fenster oder -Prozess geöffnet.",
            ),
            (
                OpenError::NetworkVolume {
                    folder: PathBuf::from("/Volumes/Share"),
                },
                "/Volumes/Share is on a network volume. Keep the library on a local disk.",
                "/Volumes/Share liegt auf einem Netzwerkvolume. Lege die Bibliothek auf einem \
                 lokalen Laufwerk ab.",
            ),
            (
                OpenError::Newer {
                    found: 3,
                    supported: 1,
                },
                "A newer NeonDojo wrote this library (schema 3; this version reads up to 1). \
                 Update NeonDojo to open it.",
                "Eine neuere NeonDojo-Version hat diese Bibliothek geschrieben (Schema 3; diese \
                 Version liest bis 1). Aktualisiere NeonDojo, um sie zu öffnen.",
            ),
            (
                OpenError::OtherDraft {
                    differences: "index notes_body is missing".into(),
                },
                "Another development build of NeonDojo created this library, and its schema \
                 differs from this build's (index notes_body is missing). Open it with the build \
                 that created it or choose another library.",
                "Ein anderer Entwicklungsbuild von NeonDojo hat diese Bibliothek erstellt, und \
                 ihr Schema weicht von dem dieses Builds ab (index notes_body is missing). Öffne \
                 sie mit dem ursprünglichen Build oder wähle eine andere Bibliothek.",
            ),
            (
                OpenError::NotALibrary,
                "This file is not a NeonDojo library.",
                "Diese Datei ist keine NeonDojo-Bibliothek.",
            ),
            (
                OpenError::Unsupported,
                "This NeonDojo library has no schema version and cannot be opened.",
                "Diese NeonDojo-Bibliothek hat keine Schemaversion und kann nicht geöffnet \
                 werden.",
            ),
            (
                OpenError::NoWal,
                "The library's volume does not support SQLite's write-ahead log. Keep the \
                 library on a local disk.",
                "Das Volume der Bibliothek unterstützt das Write-Ahead-Log von SQLite nicht. \
                 Lege die Bibliothek auf einem lokalen Laufwerk ab.",
            ),
        ];
        for (error, english, german) in cases {
            assert_eq!(library_error_message(Locale::En, &error), english);
            assert_eq!(library_error_message(Locale::De, &error), german);
        }
    }

    #[test]
    fn default_theme_directory_is_user_owned_even_before_first_import() {
        let dir = tempdir().unwrap();
        let config = resolve_bootstrap_from_path(&dir.path().join("bootstrap.json"), &[]);
        assert_eq!(config.custom_themes_dir, Some(dir.path().join("themes")));
    }

    #[test]
    fn bootstrap_resolves_gnubg_and_anki_env() {
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("bootstrap.json");

        // The environment takes priority over dotenv.
        let resolved = resolve_bootstrap_with_lookups(
            &cfg_path,
            &[],
            |key| match key {
                "GNUBG_BIN" => Some("/opt/homebrew/bin/gnubg-preferred".into()),
                _ => None,
            },
            |key| match key {
                "NEONDOJO_ANKI_CONNECT_KEY" => Some("anki-secret".into()),
                _ => None,
            },
        );
        assert_eq!(resolved.gnubg_binary, "/opt/homebrew/bin/gnubg-preferred");
        assert_eq!(resolved.anki_connect_key.as_deref(), Some("anki-secret"));

        let core = resolved.to_core_config().unwrap();
        assert_eq!(core.gnubg_binary, "/opt/homebrew/bin/gnubg-preferred");
        assert_eq!(core.anki_connect_key.as_deref(), Some("anki-secret"));

        // Fallback to GNUBG_BIN in dotenv when env is unset.
        let from_dotenv = resolve_bootstrap_with_lookups(
            &cfg_path,
            &[],
            |_| None,
            |key| match key {
                "GNUBG_BIN" => Some("/usr/local/bin/gnubg-dotenv".into()),
                _ => None,
            },
        );
        assert_eq!(from_dotenv.gnubg_binary, "/usr/local/bin/gnubg-dotenv");
    }
}
