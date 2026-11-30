//! Finder-safe macOS desktop bootstrap and shared [`DesktopAppContext`].
//!
//! Resolves PostgreSQL connection details, `gnubg` executable path (probing
//! standard macOS Homebrew / system directories when launched from Finder with
//! `CWD = /`), and custom BGBlitz theme directories without requiring a terminal
//! shell environment.

use crate::i18n::{LocaleGlobal, current_locale};
use crate::local_state::LocalUiState;
use gpui_kit::{Context, Global};
use neondojo::facade::BackendFacade;
use neondojo::runtime::{CoreConfig, CoreRuntime};
use neondojo_board::themes::{BoardThemeConfig, ThemeAtlasCache};
use neondojo_board::{BoardLabels, BoardView};
use neondojo_i18n::{I18n, Locale};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnectOptions;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// Default local PostgreSQL connection string used only when no `DATABASE_URL`,
/// `bootstrap.json`, `LocalUiState`, or `.env` entry is configured.
pub const DEFAULT_LOCAL_DATABASE_URL: &str =
    "postgres://neondojo:neondojo_local@127.0.0.1:54329/neondojo";

/// Standard macOS binary search directories probed when launching from Finder
/// (where `PATH` is minimal `/usr/bin:/bin:/usr/sbin:/sbin`).
pub const STANDARD_MACOS_BIN_DIRS: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin"];

/// Persisted Finder-safe desktop bootstrap configuration stored at
/// `~/Library/Application Support/NeonDojo/bootstrap.json`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootstrapConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gnubg_binary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_themes_dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_connections: Option<u32>,
}

impl BootstrapConfig {
    /// Default location: `~/Library/Application Support/NeonDojo/bootstrap.json`.
    pub fn default_path() -> PathBuf {
        LocalUiState::app_support_dir().join("bootstrap.json")
    }

    pub fn load_or_default(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Self>(&raw).ok())
            .unwrap_or_default()
    }

    /// Writes `bootstrap.json` atomically (`tmp` → `rename`) with `0600`
    /// owner-only permissions on Unix so database credentials are never world-readable.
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

/// Resolved concrete startup settings ready for [`CoreRuntime::start`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBootstrap {
    pub database_url: String,
    pub gnubg_binary: String,
    pub custom_themes_dir: Option<PathBuf>,
    pub max_connections: Option<u32>,
    pub anki_connect_key: Option<String>,
    pub anki_python: Option<PathBuf>,
    pub bootstrap_file: PathBuf,
}

impl ResolvedBootstrap {
    /// Builds a [`CoreConfig`] from this resolved bootstrap specification.
    pub fn to_core_config(&self) -> anyhow::Result<CoreConfig> {
        let options = PgConnectOptions::from_str(&self.database_url)?;
        let mut config = CoreConfig::new(options);
        config.gnubg_binary = self.gnubg_binary.clone();
        let app_support = LocalUiState::app_support_dir();
        let exe = std::env::current_exe().ok();
        let cwd = std::env::current_dir().ok();
        config.assessment_dotenv_paths =
            assessment_dotenv_paths_from(&app_support, exe.as_deref(), cwd.as_deref());
        config.anki_connect_key = self.anki_connect_key.clone();
        config.anki_python = self.anki_python.clone();
        if let Some(max_conns) = self.max_connections {
            config = config.with_max_connections(&max_conns.to_string())?;
        }
        Ok(config)
    }

    /// Returns a display-safe URL with any password replaced by `***`.
    pub fn redacted_database_url(&self) -> String {
        redact_database_url(&self.database_url)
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

/// Redacts any password segment in a PostgreSQL URI before surfacing it in UI banners.
pub fn redact_database_url(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return url.to_string();
    };
    let rest = &url[scheme_end + 3..];
    let Some(at_pos) = rest.find('@') else {
        return url.to_string();
    };
    let userinfo = &rest[..at_pos];
    let host_and_path = &rest[at_pos..];
    match userinfo.find(':') {
        Some(colon) => format!(
            "{}://{}:***{}",
            &url[..scheme_end],
            &userinfo[..colon],
            host_and_path
        ),
        None => url.to_string(),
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

fn dir_has_zip_archives(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        path.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    })
}

/// Candidate BGBlitz `themes/` directories in priority order:
/// 1. User Application Support override (`~/Library/Application Support/NeonDojo/themes`)
/// 2. Bundled `.app` resources (`<NeonDojo.app>/Contents/Resources/themes`)
/// 3. Current working directory (`./themes`)
/// 4. Ancestors of the running executable (finds `<repo>/themes` when launched from
///    `target/local-desktop/NeonDojo.app/Contents/MacOS/neondojo-desktop` or `target/debug/...`).
fn candidate_themes_dirs(
    app_support: &Path,
    cwd: Option<&Path>,
    exe: Option<&Path>,
) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    candidates.push(app_support.join("themes"));

    if let Some(exe_path) = exe
        && let Some(macos_dir) = exe_path.parent()
        && let Some(contents_dir) = macos_dir.parent()
    {
        let bundle_themes = contents_dir.join("Resources").join("themes");
        if !candidates.contains(&bundle_themes) {
            candidates.push(bundle_themes);
        }
    }

    if let Some(cwd_path) = cwd {
        let cwd_themes = cwd_path.join("themes");
        if !candidates.contains(&cwd_themes) {
            candidates.push(cwd_themes);
        }
    }

    if let Some(exe_path) = exe {
        for ancestor in exe_path.ancestors().skip(1).take(7) {
            let repo_themes = ancestor.join("themes");
            if !candidates.contains(&repo_themes) {
                candidates.push(repo_themes);
            }
        }
    }

    candidates
}

pub fn resolve_themes_dir_from(
    app_support: &Path,
    cwd: Option<&Path>,
    exe: Option<&Path>,
) -> Option<PathBuf> {
    let candidates = candidate_themes_dirs(app_support, cwd, exe);
    if let Some(with_zips) = candidates.iter().find(|dir| dir_has_zip_archives(dir)) {
        return Some(with_zips.clone());
    }
    candidates.into_iter().find(|dir| dir.is_dir())
}

fn resolve_default_themes_dir() -> Option<PathBuf> {
    let app_support = LocalUiState::app_support_dir();
    let cwd = std::env::current_dir().ok();
    let exe = std::env::current_exe().ok();
    resolve_themes_dir_from(&app_support, cwd.as_deref(), exe.as_deref())
}

/// Resolves Finder-safe desktop bootstrap settings from env vars, `bootstrap.json`,
/// `LocalUiState`, `.env` fallbacks, and standard macOS binary directories.
pub fn resolve_bootstrap_config(local_state: &LocalUiState) -> ResolvedBootstrap {
    let bootstrap_file = BootstrapConfig::default_path();
    resolve_bootstrap_from_path(local_state, &bootstrap_file, &default_gnubg_probe_dirs())
}

pub fn resolve_bootstrap_from_path(
    local_state: &LocalUiState,
    bootstrap_file: &Path,
    probe_dirs: &[PathBuf],
) -> ResolvedBootstrap {
    let env_var = |key: &str| std::env::var(key).ok().filter(|s| !s.trim().is_empty());
    resolve_bootstrap_with_lookups(
        local_state,
        bootstrap_file,
        probe_dirs,
        env_var,
        find_dotenv_value,
    )
}

fn parse_max_connections(raw: &str) -> Option<u32> {
    match raw.trim().parse::<u32>() {
        Ok(n) if (1..=1000).contains(&n) => Some(n),
        _ => {
            tracing::warn!(
                value = raw,
                "ignoring invalid NEONDOJO_DB_MAX_CONNECTIONS (expected 1..=1000)"
            );
            None
        }
    }
}

fn resolve_bootstrap_with_lookups(
    local_state: &LocalUiState,
    bootstrap_file: &Path,
    probe_dirs: &[PathBuf],
    env_lookup: impl Fn(&str) -> Option<String>,
    dotenv_lookup: impl Fn(&str) -> Option<String>,
) -> ResolvedBootstrap {
    let file_cfg = BootstrapConfig::load_or_default(bootstrap_file);

    let database_url = env_lookup("DATABASE_URL")
        .or_else(|| {
            file_cfg
                .database_url
                .clone()
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| {
            local_state
                .bootstrap
                .database_url
                .clone()
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| dotenv_lookup("DATABASE_URL"))
        .unwrap_or_else(|| DEFAULT_LOCAL_DATABASE_URL.to_string());

    let gnubg_binary = env_lookup("GNUBG_BIN")
        .or_else(|| env_lookup("GNUBG_BINARY"))
        .or_else(|| {
            file_cfg
                .gnubg_binary
                .clone()
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| dotenv_lookup("GNUBG_BIN"))
        .or_else(|| dotenv_lookup("GNUBG_BINARY"))
        .or_else(|| probe_gnubg_in_dirs(probe_dirs))
        .unwrap_or_else(|| "gnubg".to_string());

    let max_connections = env_lookup("NEONDOJO_DB_MAX_CONNECTIONS")
        .and_then(|s| parse_max_connections(&s))
        .or(file_cfg.max_connections)
        .or_else(|| {
            dotenv_lookup("NEONDOJO_DB_MAX_CONNECTIONS").and_then(|s| parse_max_connections(&s))
        });

    let anki_connect_key = env_lookup("NEONDOJO_ANKI_CONNECT_KEY")
        .or_else(|| dotenv_lookup("NEONDOJO_ANKI_CONNECT_KEY"));

    let anki_python = env_lookup("NEONDOJO_ANKI_PYTHON")
        .or_else(|| dotenv_lookup("NEONDOJO_ANKI_PYTHON"))
        .map(PathBuf::from);

    let custom_themes_dir = file_cfg
        .custom_themes_dir
        .or_else(|| local_state.bootstrap.custom_themes_dir.clone())
        .or_else(resolve_default_themes_dir);

    ResolvedBootstrap {
        database_url,
        gnubg_binary,
        custom_themes_dir,
        max_connections,
        anki_connect_key,
        anki_python,
        bootstrap_file: bootstrap_file.to_path_buf(),
    }
}

/// Lifecycle state of the in-process PostgreSQL / [`CoreRuntime`] backend.
#[derive(Clone)]
pub enum BackendConnectionState {
    /// Not started (e.g. unit/headless UI tests that do not open PostgreSQL).
    Idle,
    /// Connecting to PostgreSQL and running baseline checks/migrations.
    Connecting,
    /// Ready with a live in-process [`BackendFacade`] and supervised [`CoreRuntime`].
    Connected {
        runtime: Arc<CoreRuntime>,
        facade: Box<BackendFacade>,
    },
    /// Database unreachable or initialization failed; surfaces a retry/configure UI.
    Failed {
        database_url_redacted: String,
        message: String,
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
                database_url_redacted,
                message,
            } => Some((database_url_redacted.as_str(), message.as_str())),
            _ => None,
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
}

impl Global for DesktopAppContext {}

impl DesktopAppContext {
    pub fn new(bootstrap: ResolvedBootstrap) -> Self {
        let themes_dir = bootstrap.custom_themes_dir.clone();
        Self {
            bootstrap,
            connection: BackendConnectionState::Idle,
            board_atlas: Arc::new(Mutex::new(ThemeAtlasCache::new(themes_dir, 4))),
            board_config: BoardThemeConfig::default(),
            reset_generation: 0,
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
        self.connection = BackendConnectionState::Connecting;
    }

    /// Transitions to [`BackendConnectionState::Connecting`] and returns any
    /// previously connected [`CoreRuntime`] so the caller can shut it down
    /// cleanly before starting a replacement runtime.
    pub fn take_runtime_for_connecting(&mut self) -> Option<Arc<CoreRuntime>> {
        match std::mem::replace(&mut self.connection, BackendConnectionState::Connecting) {
            BackendConnectionState::Connected { runtime, .. } => Some(runtime),
            _ => None,
        }
    }

    /// Transitions to [`BackendConnectionState::Idle`] and returns any
    /// connected [`CoreRuntime`] for graceful shutdown on application quit.
    pub fn take_runtime_for_shutdown(&mut self) -> Option<Arc<CoreRuntime>> {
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
        self.connection = BackendConnectionState::Failed {
            database_url_redacted: self.bootstrap.redacted_database_url(),
            message: message.into(),
        };
    }

    pub fn update_database_url(&mut self, url: String) -> std::io::Result<()> {
        let mut cfg = BootstrapConfig::load_or_default(&self.bootstrap.bootstrap_file);
        cfg.database_url = Some(url.clone());
        cfg.save_atomic(&self.bootstrap.bootstrap_file)?;
        self.bootstrap.database_url = url;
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
pub(crate) fn themed_board(id: &'static str, cx: &mut Context<BoardView>) -> BoardView {
    let desktop = cx.try_global::<DesktopAppContext>();
    let atlas = desktop
        .map(|ctx| Arc::clone(&ctx.board_atlas))
        .unwrap_or_else(|| Arc::new(Mutex::new(ThemeAtlasCache::default())));
    let mut config = desktop
        .map(|ctx| ctx.board_config.clone())
        .unwrap_or_else(|| BoardThemeConfig {
            board_theme: cx.try_global::<LocalUiState>().map_or_else(
                || BoardThemeConfig::default().board_theme,
                |state| state.board_theme.clone(),
            ),
            ..BoardThemeConfig::default()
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
    fn redacts_password_from_postgres_uri() {
        assert_eq!(
            redact_database_url("postgres://neondojo:secret_pw@127.0.0.1:54329/neondojo"),
            "postgres://neondojo:***@127.0.0.1:54329/neondojo"
        );
        assert_eq!(
            redact_database_url("postgres://neondojo@127.0.0.1:54329/neondojo"),
            "postgres://neondojo@127.0.0.1:54329/neondojo"
        );
    }

    #[test]
    fn parses_dotenv_lines_with_quotes_and_comments() {
        let env = r#"
            # Comment line
            export DATABASE_URL="postgres://u:p@localhost:5432/db"
            GNUBG_BINARY='/opt/homebrew/bin/gnubg'
            PLAIN=hello # trailing comment
        "#;
        assert_eq!(
            parse_dotenv_value(env, "DATABASE_URL").as_deref(),
            Some("postgres://u:p@localhost:5432/db")
        );
        assert_eq!(
            parse_dotenv_value(env, "GNUBG_BINARY").as_deref(),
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
            database_url: Some("postgres://u:p@127.0.0.1:54329/custom".into()),
            gnubg_binary: Some("/opt/homebrew/bin/gnubg".into()),
            custom_themes_dir: Some(dir.path().join("themes")),
            max_connections: Some(12),
        };
        cfg.save_atomic(&cfg_path).unwrap();
        let loaded = BootstrapConfig::load_or_default(&cfg_path);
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
    fn resolves_bgblitz_themes_from_bundle_resources_or_repo_ancestors_when_cwd_is_root() {
        let dir = tempdir().expect("temp dir");
        let app_support = dir.path().join("AppSupport");
        let repo = dir.path().join("bgtutor");
        let repo_themes = repo.join("themes");
        let bundle_macos = repo
            .join("target")
            .join("local-desktop")
            .join("NeonDojo.app")
            .join("Contents")
            .join("MacOS");
        let bundle_resources_themes = repo
            .join("target")
            .join("local-desktop")
            .join("NeonDojo.app")
            .join("Contents")
            .join("Resources")
            .join("themes");
        fs::create_dir_all(&repo_themes).unwrap();
        fs::create_dir_all(&bundle_macos).unwrap();
        let fake_exe = bundle_macos.join("neondojo-desktop");
        fs::write(&fake_exe, b"").unwrap();
        fs::write(repo_themes.join("bg_classic.zip"), b"PK").unwrap();

        // Launched from Finder (cwd = /) without bundled themes -> finds <repo>/themes via exe ancestors.
        let found_repo =
            resolve_themes_dir_from(&app_support, Some(Path::new("/")), Some(&fake_exe));
        assert_eq!(found_repo.as_deref(), Some(repo_themes.as_path()));

        // When Contents/Resources/themes has ZIP archives, bundle Resources take priority over repo walk.
        fs::create_dir_all(&bundle_resources_themes).unwrap();
        fs::write(bundle_resources_themes.join("bg_classic.zip"), b"PK").unwrap();
        let found_bundle =
            resolve_themes_dir_from(&app_support, Some(Path::new("/")), Some(&fake_exe));
        assert_eq!(
            found_bundle.as_deref(),
            Some(bundle_resources_themes.as_path())
        );

        // User Application Support override takes highest priority when populated with ZIPs.
        let user_themes = app_support.join("themes");
        fs::create_dir_all(&user_themes).unwrap();
        fs::write(user_themes.join("custom.zip"), b"PK").unwrap();
        let found_user =
            resolve_themes_dir_from(&app_support, Some(Path::new("/")), Some(&fake_exe));
        assert_eq!(found_user.as_deref(), Some(user_themes.as_path()));
    }

    #[test]
    fn bootstrap_resolves_gnubg_bin_preferred_max_connections_and_anki_env() {
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("bootstrap.json");
        let local = LocalUiState::default();

        // GNUBG_BIN takes priority over GNUBG_BINARY, and dotenv provides
        // max_connections and Anki settings when env vars are unset.
        let resolved = resolve_bootstrap_with_lookups(
            &local,
            &cfg_path,
            &[],
            |key| match key {
                "GNUBG_BIN" => Some("/opt/homebrew/bin/gnubg-preferred".into()),
                "GNUBG_BINARY" => Some("/usr/local/bin/gnubg-legacy".into()),
                _ => None,
            },
            |key| match key {
                "NEONDOJO_DB_MAX_CONNECTIONS" => Some("24".into()),
                "NEONDOJO_ANKI_CONNECT_KEY" => Some("anki-secret".into()),
                "NEONDOJO_ANKI_PYTHON" => Some("/opt/anki/venv/bin/python".into()),
                _ => None,
            },
        );
        assert_eq!(resolved.gnubg_binary, "/opt/homebrew/bin/gnubg-preferred");
        assert_eq!(resolved.max_connections, Some(24));
        assert_eq!(resolved.anki_connect_key.as_deref(), Some("anki-secret"));
        assert_eq!(
            resolved.anki_python.as_deref(),
            Some(Path::new("/opt/anki/venv/bin/python"))
        );

        let core = resolved.to_core_config().unwrap();
        assert_eq!(core.gnubg_binary, "/opt/homebrew/bin/gnubg-preferred");
        assert_eq!(core.anki_connect_key.as_deref(), Some("anki-secret"));
        assert_eq!(
            core.anki_python.as_deref(),
            Some(Path::new("/opt/anki/venv/bin/python"))
        );

        // Fallback to GNUBG_BINARY in dotenv when GNUBG_BIN is absent.
        let legacy = resolve_bootstrap_with_lookups(
            &local,
            &cfg_path,
            &[],
            |_| None,
            |key| match key {
                "GNUBG_BINARY" => Some("/usr/local/bin/gnubg-legacy".into()),
                _ => None,
            },
        );
        assert_eq!(legacy.gnubg_binary, "/usr/local/bin/gnubg-legacy");
    }
}
