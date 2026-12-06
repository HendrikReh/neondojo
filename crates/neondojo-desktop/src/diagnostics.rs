//! Privacy-safe desktop diagnostics, credential redaction, and size-bounded
//! rotating file logging for Finder-launched macOS sessions.

use chrono::Utc;
use neondojo::domain_error::DomainError;
use neondojo_i18n::{I18n, Locale};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use uuid::Uuid;

/// Active log file name inside `~/Library/Logs/NeonDojo/`.
pub const LOG_FILE_NAME: &str = "neondojo.log";

/// Maximum size in bytes of the active log file before rotation (2 MiB).
pub const DEFAULT_MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;

/// Maximum number of rotated backup log files retained (`neondojo.log.1..=3`).
pub const DEFAULT_MAX_LOG_BACKUPS: usize = 3;

/// Returns the default NeonDojo log directory (`~/Library/Logs/NeonDojo` on macOS).
pub fn default_log_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        dirs::home_dir().map(|home| home.join("Library").join("Logs").join("NeonDojo"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Some(crate::local_state::LocalUiState::app_support_dir().join("logs"))
    }
}

/// Returns the default active log file path (`~/Library/Logs/NeonDojo/neondojo.log`).
pub fn default_log_file_path() -> Option<PathBuf> {
    default_log_dir().map(|dir| dir.join(LOG_FILE_NAME))
}

/// Redacts passwords from any `postgres://` or `postgresql://` URI embedded in
/// `input`, including both `user:password@host` authority segments and
/// `password=...` query parameters.
pub fn redact_postgres_uri(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some((idx, scheme_len)) = find_next_postgres_scheme(rest) {
        out.push_str(&rest[..idx]);
        let uri_start = &rest[idx..];
        let uri_end = find_uri_end(uri_start);
        let uri = &uri_start[..uri_end];
        out.push_str(&redact_single_postgres_uri(uri, scheme_len));
        rest = &uri_start[uri_end..];
    }

    out.push_str(rest);
    out
}

fn find_next_postgres_scheme(s: &str) -> Option<(usize, usize)> {
    let lower = s.to_ascii_lowercase();
    let pg = lower.find("postgres://").map(|i| (i, "postgres://".len()));
    let pg_long = lower
        .find("postgresql://")
        .map(|i| (i, "postgresql://".len()));
    match (pg, pg_long) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn find_uri_end(uri_start: &str) -> usize {
    uri_start
        .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ')' | ']' | '>' | ',' | ';'))
        .unwrap_or(uri_start.len())
}

fn redact_single_postgres_uri(uri: &str, scheme_len: usize) -> String {
    let scheme = &uri[..scheme_len];
    let after_scheme = &uri[scheme_len..];

    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..authority_end];
    let suffix = &after_scheme[authority_end..];

    let redacted_authority = if let Some(at_pos) = authority.rfind('@') {
        let userinfo = &authority[..at_pos];
        let host = &authority[at_pos..];
        if let Some(colon) = userinfo.find(':') {
            format!("{}:***{host}", &userinfo[..colon])
        } else {
            authority.to_string()
        }
    } else {
        authority.to_string()
    };

    let redacted_suffix = redact_password_query_params(suffix);
    format!("{scheme}{redacted_authority}{redacted_suffix}")
}

fn redact_password_query_params(suffix: &str) -> String {
    let Some(q_pos) = suffix.find('?') else {
        return suffix.to_string();
    };
    let path = &suffix[..q_pos];
    let after_q = &suffix[q_pos + 1..];
    let (query, fragment) = match after_q.find('#') {
        Some(hash) => (&after_q[..hash], &after_q[hash..]),
        None => (after_q, ""),
    };

    let redacted_query: String = query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((k, _)) if k.eq_ignore_ascii_case("password") => format!("{k}=***"),
            _ => pair.to_string(),
        })
        .collect::<Vec<_>>()
        .join("&");

    format!("{path}?{redacted_query}{fragment}")
}

/// Privacy-safe summary of the most recent backend [`DomainError`].
///
/// Deliberately records only structured `kind`, optional `code`, and UTC
/// timestamp—never free-text messages that could contain match or player names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedDomainError {
    pub kind: String,
    pub code: Option<String>,
    pub recorded_at_utc: String,
}

impl RecordedDomainError {
    pub fn from_domain_error(err: &DomainError) -> Self {
        Self {
            kind: format!("{:?}", err.kind),
            code: err.body.code.clone(),
            recorded_at_utc: Utc::now().to_rfc3339(),
        }
    }

    pub fn display_summary(&self) -> String {
        match self.code.as_deref() {
            Some(code) if !code.is_empty() => format!("{} ({code})", self.kind),
            _ => self.kind.clone(),
        }
    }
}

#[cfg(not(test))]
static LAST_DOMAIN_ERROR: std::sync::LazyLock<Mutex<Option<RecordedDomainError>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

// Tests run in parallel in one process and each on its own thread. A slot per
// thread keeps the error one test recorded from being replaced by another's.
#[cfg(test)]
thread_local! {
    static LAST_DOMAIN_ERROR: std::cell::RefCell<Option<RecordedDomainError>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(not(test))]
fn with_last_domain_error<R>(f: impl FnOnce(&mut Option<RecordedDomainError>) -> R) -> Option<R> {
    LAST_DOMAIN_ERROR.lock().ok().map(|mut slot| f(&mut slot))
}

#[cfg(test)]
fn with_last_domain_error<R>(f: impl FnOnce(&mut Option<RecordedDomainError>) -> R) -> Option<R> {
    Some(LAST_DOMAIN_ERROR.with_borrow_mut(f))
}

/// Records the most recent backend [`DomainError`] kind and code for diagnostics.
pub fn record_domain_error(err: &DomainError) {
    let recorded = RecordedDomainError::from_domain_error(err);
    with_last_domain_error(|slot| *slot = Some(recorded));
}

/// Returns the most recently recorded backend [`DomainError`] kind/code, if any.
pub fn last_domain_error() -> Option<RecordedDomainError> {
    with_last_domain_error(|slot| slot.clone()).flatten()
}

/// Clears the recorded last backend error (primarily for tests and app resets).
pub fn clear_last_domain_error() {
    with_last_domain_error(|slot| *slot = None);
}

/// Privacy-safe storage diagnostics snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageDiagnostics {
    pub mode: String,
    pub health: String,
    pub target_redacted: Option<String>,
    pub error_redacted: Option<String>,
}

/// Privacy-safe engine status & version snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineDiagnostics {
    pub available: bool,
    pub status: String,
    pub version: Option<String>,
    pub fork_url: Option<String>,
}

/// Privacy-safe diagnostics payload surfaced by `Help -> Diagnostics`.
///
/// Explicitly excludes match records, player names, and personal notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticsSnapshot {
    pub app_release: String,
    pub app_commit: Option<String>,
    pub storage: StorageDiagnostics,
    pub gnubg: EngineDiagnostics,
    pub neongammon: EngineDiagnostics,
    pub tachiai: EngineDiagnostics,
    pub puretd: EngineDiagnostics,
    pub active_analysis_jobs: usize,
    pub tracked_bulk_job_ids: Vec<Uuid>,
    pub active_play_session_id: Option<Uuid>,
    pub last_domain_error: Option<RecordedDomainError>,
    pub log_file_path: Option<PathBuf>,
}

impl DiagnosticsSnapshot {
    /// Formats a privacy-safe, credential-redacted diagnostics report suitable
    /// for display or copying to the clipboard.
    pub fn format_report(&self, locale: Locale) -> String {
        let unavailable = I18n::t(locale, "app", "versions.unavailable");
        let available = I18n::t(locale, "version-info", "available");
        let none = I18n::t(locale, "version-info", "none");

        let mut lines = vec![
            format!(
                "{}: {}",
                I18n::t(locale, "version-info", "appVersion"),
                if self.app_release.is_empty() {
                    unavailable
                } else {
                    self.app_release.as_str()
                }
            ),
            format!(
                "{}: {}",
                I18n::t(locale, "version-info", "appCommit"),
                self.app_commit
                    .as_deref()
                    .filter(|c| !c.is_empty())
                    .unwrap_or(unavailable)
            ),
            format!(
                "{}: {}",
                I18n::t(locale, "version-info", "storageMode"),
                redact_postgres_uri(&self.storage.mode)
            ),
            format!(
                "{}: {}{}",
                I18n::t(locale, "version-info", "storageHealth"),
                redact_postgres_uri(&self.storage.health),
                self.storage
                    .target_redacted
                    .as_deref()
                    .filter(|t| !t.is_empty())
                    .map(|t| format!(" ({})", redact_postgres_uri(t)))
                    .unwrap_or_default()
            ),
        ];

        if let Some(err) = self
            .storage
            .error_redacted
            .as_deref()
            .filter(|e| !e.trim().is_empty())
        {
            lines.push(format!("Storage error: {}", redact_postgres_uri(err)));
        }

        // An engine's version, else its status.
        let engine_text = |engine: &EngineDiagnostics| {
            engine
                .version
                .as_deref()
                .filter(|d| !d.trim().is_empty())
                .map(redact_postgres_uri)
                .unwrap_or_else(|| {
                    if !engine.status.is_empty() {
                        engine.status.clone()
                    } else if engine.available {
                        available.to_string()
                    } else {
                        unavailable.to_string()
                    }
                })
        };
        lines.push(format!("GNU Backgammon: {}", engine_text(&self.gnubg)));
        lines.push(format!("NeonGammon: {}", engine_text(&self.neongammon)));
        lines.push(format!("TachiAI: {}", engine_text(&self.tachiai)));
        lines.push(format!("PureTD: {}", engine_text(&self.puretd)));

        if let Some(url) = self.neongammon.fork_url.as_deref() {
            lines.push(format!(
                "{}: {}",
                I18n::t(locale, "app", "versions.neongammonSource"),
                redact_postgres_uri(url)
            ));
        }

        let jobs_summary = if self.tracked_bulk_job_ids.is_empty() {
            self.active_analysis_jobs.to_string()
        } else {
            let ids = self
                .tracked_bulk_job_ids
                .iter()
                .map(Uuid::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            format!("{} [{}]", self.active_analysis_jobs, ids)
        };
        lines.push(format!(
            "{}: {jobs_summary}",
            I18n::t(locale, "version-info", "activeJobs")
        ));

        lines.push(format!(
            "{}: {}",
            I18n::t(locale, "version-info", "activeSession"),
            self.active_play_session_id
                .map(|id| id.to_string())
                .unwrap_or_else(|| none.to_string())
        ));

        lines.push(format!(
            "{}: {}",
            I18n::t(locale, "version-info", "lastError"),
            self.last_domain_error
                .as_ref()
                .map(|err| format!("{} @ {}", err.display_summary(), err.recorded_at_utc))
                .unwrap_or_else(|| none.to_string())
        ));

        if let Some(path) = &self.log_file_path {
            lines.push(format!(
                "{}: {}",
                I18n::t(locale, "version-info", "logFile"),
                path.display()
            ));
        }

        lines.join("\n")
    }
}

// ---------------------------------------------------------------------------
// Size-bounded rotating log writer with credential redaction
// ---------------------------------------------------------------------------

struct RotatingFileState {
    dir: PathBuf,
    base_name: String,
    max_bytes: u64,
    max_backups: usize,
    current_size: u64,
    file: Option<File>,
}

impl RotatingFileState {
    fn open(
        dir: PathBuf,
        base_name: String,
        max_bytes: u64,
        max_backups: usize,
    ) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let active_path = dir.join(&base_name);
        let file = open_private_log_file(&active_path, true)?;
        let current_size = file.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(Self {
            dir,
            base_name,
            max_bytes: max_bytes.max(1),
            max_backups,
            current_size,
            file: Some(file),
        })
    }

    fn active_path(&self) -> PathBuf {
        self.dir.join(&self.base_name)
    }

    fn backup_path(&self, index: usize) -> PathBuf {
        self.dir.join(format!("{}.{index}", self.base_name))
    }

    fn rotate(&mut self) -> io::Result<()> {
        if let Some(mut file) = self.file.take() {
            let _ = file.flush();
        }
        if self.max_backups == 0 {
            let _ = fs::remove_file(self.active_path());
        } else {
            let oldest = self.backup_path(self.max_backups);
            if oldest.exists() {
                let _ = fs::remove_file(&oldest);
            }
            for idx in (1..self.max_backups).rev() {
                let src = self.backup_path(idx);
                let dst = self.backup_path(idx + 1);
                if src.exists() {
                    let _ = fs::rename(&src, &dst);
                }
            }
            let active = self.active_path();
            if active.exists() {
                let _ = fs::rename(&active, self.backup_path(1));
            }
        }
        let fresh = open_private_log_file(&self.active_path(), false)?;
        self.current_size = 0;
        self.file = Some(fresh);
        Ok(())
    }

    fn write_redacted_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let incoming = bytes.len() as u64;
        if self.current_size > 0 && self.current_size.saturating_add(incoming) > self.max_bytes {
            self.rotate()?;
        }
        if self.file.is_none() {
            self.file = Some(open_private_log_file(&self.active_path(), true)?);
        }
        if let Some(file) = self.file.as_mut() {
            file.write_all(bytes)?;
            self.current_size = self.current_size.saturating_add(incoming);
        }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(file) = self.file.as_mut() {
            file.flush()?;
        }
        Ok(())
    }
}

fn open_private_log_file(path: &Path, append: bool) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.create(true).write(true);
    if append {
        opts.append(true);
    } else {
        opts.truncate(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

/// Thread-safe size-bounded rotating log file writer that redacts PostgreSQL
/// credentials before writing to disk.
#[derive(Clone)]
pub struct RotatingLogWriter {
    state: Arc<Mutex<RotatingFileState>>,
}

impl RotatingLogWriter {
    pub fn new(
        dir: impl Into<PathBuf>,
        base_name: impl Into<String>,
        max_bytes: u64,
        max_backups: usize,
    ) -> io::Result<Self> {
        let state = RotatingFileState::open(dir.into(), base_name.into(), max_bytes, max_backups)?;
        Ok(Self {
            state: Arc::new(Mutex::new(state)),
        })
    }

    /// Writes a complete log payload after credential redaction.
    pub fn write_entry(&self, raw: &str) -> io::Result<()> {
        let redacted = redact_postgres_uri(raw);
        let mut guard = self
            .state
            .lock()
            .map_err(|_| io::Error::other("rotating log mutex poisoned"))?;
        guard.write_redacted_bytes(redacted.as_bytes())?;
        guard.flush()
    }
}

/// Per-event buffered writer returned by [`RotatingLogWriter`]'s `MakeWriter`
/// implementation so URIs are never split mid-token across `write()` calls.
pub struct RotatingLogEventGuard {
    state: Arc<Mutex<RotatingFileState>>,
    buffer: Vec<u8>,
}

impl Write for RotatingLogEventGuard {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.buffer.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flush_buffer()
    }
}

impl RotatingLogEventGuard {
    fn flush_buffer(&mut self) -> io::Result<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let text = String::from_utf8_lossy(&self.buffer);
        let redacted = redact_postgres_uri(&text);
        self.buffer.clear();
        if let Ok(mut guard) = self.state.lock() {
            guard.write_redacted_bytes(redacted.as_bytes())?;
            guard.flush()?;
        }
        Ok(())
    }
}

impl Drop for RotatingLogEventGuard {
    fn drop(&mut self) {
        let _ = self.flush_buffer();
    }
}

impl<'a> MakeWriter<'a> for RotatingLogWriter {
    type Writer = RotatingLogEventGuard;

    fn make_writer(&'a self) -> Self::Writer {
        RotatingLogEventGuard {
            state: Arc::clone(&self.state),
            buffer: Vec::with_capacity(256),
        }
    }
}

/// Per-event buffered stderr writer that redacts PostgreSQL credentials before
/// emitting to stderr.
#[derive(Clone, Copy, Default)]
pub struct RedactingStderrWriter;

pub struct RedactingStderrGuard {
    buffer: Vec<u8>,
}

impl Write for RedactingStderrGuard {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.buffer.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flush_buffer()
    }
}

impl RedactingStderrGuard {
    fn flush_buffer(&mut self) -> io::Result<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let text = String::from_utf8_lossy(&self.buffer);
        let redacted = redact_postgres_uri(&text);
        self.buffer.clear();
        let mut stderr = io::stderr().lock();
        stderr.write_all(redacted.as_bytes())?;
        stderr.flush()
    }
}

impl Drop for RedactingStderrGuard {
    fn drop(&mut self) {
        let _ = self.flush_buffer();
    }
}

impl<'a> MakeWriter<'a> for RedactingStderrWriter {
    type Writer = RedactingStderrGuard;

    fn make_writer(&'a self) -> Self::Writer {
        RedactingStderrGuard {
            buffer: Vec::with_capacity(256),
        }
    }
}

/// Initializes desktop `tracing` with credential-redacting stderr logging and a
/// size-bounded rotating file layer under `~/Library/Logs/NeonDojo/neondojo.log`.
///
/// Falls back cleanly to stderr-only logging if the log directory cannot be
/// opened so startup never fails on restricted filesystems.
pub fn init_desktop_logging(default_filter: &str) {
    let env_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_filter));

    let stderr_layer = tracing_subscriber::fmt::layer().with_writer(RedactingStderrWriter);

    let file_layer = default_log_dir()
        .and_then(|dir| {
            RotatingLogWriter::new(
                dir,
                LOG_FILE_NAME,
                DEFAULT_MAX_LOG_BYTES,
                DEFAULT_MAX_LOG_BACKUPS,
            )
            .ok()
        })
        .map(|writer| {
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(writer)
        });

    let _ = tracing_subscriber::registry()
        .with(env_filter)
        .with(stderr_layer)
        .with(file_layer)
        .try_init();
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn redact_postgres_uri_redacts_embedded_uris_and_query_passwords() {
        assert_eq!(
            redact_postgres_uri("postgres://neondojo:super_secret@127.0.0.1:54329/neondojo"),
            "postgres://neondojo:***@127.0.0.1:54329/neondojo"
        );
        assert_eq!(
            redact_postgres_uri(
                "connect failed for postgresql://admin:p@ss:word@db.internal:5432/prod?sslmode=require&password=extra_secret (timeout)"
            ),
            "connect failed for postgresql://admin:***@db.internal:5432/prod?sslmode=require&password=*** (timeout)"
        );
        assert_eq!(
            redact_postgres_uri("postgres://neondojo@127.0.0.1:54329/neondojo"),
            "postgres://neondojo@127.0.0.1:54329/neondojo"
        );
        assert_eq!(
            redact_postgres_uri("plain log line without credentials"),
            "plain log line without credentials"
        );
    }

    #[test]
    fn diagnostics_formatter_redacts_credentials_and_excludes_user_payloads() {
        use neondojo::api::ErrorBody;
        use neondojo::domain_error::ErrorKind;

        // Record a DomainError whose raw message contains sensitive player/match text;
        // RecordedDomainError must keep only kind + code.
        let raw_err = DomainError::new(
            ErrorKind::Conflict,
            ErrorBody {
                error: "Player Alice vs Bob in Secret Tournament Match note: private-note-xyz"
                    .into(),
                code: Some("database_busy".into()),
                issues: None,
            },
        );
        let recorded = RecordedDomainError::from_domain_error(&raw_err);
        assert_eq!(recorded.kind, "Conflict");
        assert_eq!(recorded.code.as_deref(), Some("database_busy"));

        let job_id = Uuid::new_v4();
        let session_id = Uuid::new_v4();
        let snapshot = DiagnosticsSnapshot {
            app_release: "2.0.0".into(),
            app_commit: Some("abc1234".into()),
            storage: StorageDiagnostics {
                mode: "PostgreSQL".into(),
                health: "Failed".into(),
                target_redacted: Some(
                    "postgres://neondojo:topsecret_pw@127.0.0.1:54329/neondojo".into(),
                ),
                error_redacted: Some(
                    "connection refused at postgresql://neondojo:other_pw@127.0.0.1:54329/neondojo?password=qpw"
                        .into(),
                ),
            },
            gnubg: EngineDiagnostics {
                available: true,
                status: "Ready".into(),
                version: Some("GNU Backgammon 1.08.003".into()),
                fork_url: None,
            },
            neongammon: EngineDiagnostics {
                available: true,
                status: "Ready".into(),
                version: Some("NeonGammon 4.1.0; model abcd".into()),
                fork_url: Some("https://github.com/HendrikReh/neongammon/commit/81aec61".into()),
            },
            tachiai: EngineDiagnostics {
                available: false,
                status: "Unavailable".into(),
                version: None,
                fork_url: None,
            },
            puretd: EngineDiagnostics {
                available: true,
                status: "Ready".into(),
                version: Some("0.1.0".into()),
                fork_url: None,
            },
            active_analysis_jobs: 2,
            tracked_bulk_job_ids: vec![job_id],
            active_play_session_id: Some(session_id),
            last_domain_error: Some(recorded),
            log_file_path: Some(PathBuf::from("/Users/test/Library/Logs/NeonDojo/neondojo.log")),
        };

        let report = snapshot.format_report(Locale::En);
        assert!(report.contains("2.0.0"));
        assert!(report.contains("abc1234"));
        assert!(report.contains("GNU Backgammon 1.08.003"));
        assert!(report.contains("NeonGammon: NeonGammon 4.1.0; model abcd"));
        assert!(report.contains("TachiAI: Unavailable"));
        assert!(report.contains("PureTD: 0.1.0"));
        assert!(report.contains(&job_id.to_string()));
        assert!(report.contains(&session_id.to_string()));
        assert!(report.contains("Conflict (database_busy)"));
        assert!(report.contains("postgres://neondojo:***@127.0.0.1:54329/neondojo"));
        assert!(report.contains("postgresql://neondojo:***@127.0.0.1:54329/neondojo?password=***"));

        // Must never leak raw passwords or match/player/note strings.
        for forbidden in [
            "topsecret_pw",
            "other_pw",
            "qpw",
            "Alice",
            "Bob",
            "Secret Tournament",
            "private-note-xyz",
        ] {
            assert!(
                !report.contains(forbidden),
                "diagnostics report leaked forbidden string `{forbidden}`:\n{report}"
            );
        }
    }

    #[test]
    fn rotating_log_writer_bounds_file_size_and_redacts_credentials() {
        let dir = tempdir().expect("tempdir");
        let writer = RotatingLogWriter::new(dir.path(), LOG_FILE_NAME, 120, 2).expect("writer");

        for i in 0..8 {
            let mut guard = writer.make_writer();
            // Split the URI across multiple write() calls to verify buffering prevents leaks.
            write!(guard, "line {i}: postgres://neondojo:").unwrap();
            writeln!(guard, "secret_pw_{i}@127.0.0.1:54329/neondojo").unwrap();
        }

        let active = dir.path().join("neondojo.log");
        let backup1 = dir.path().join("neondojo.log.1");
        let backup2 = dir.path().join("neondojo.log.2");
        let backup3 = dir.path().join("neondojo.log.3");

        assert!(active.is_file(), "active log should exist");
        assert!(backup1.is_file(), "first rotated backup should exist");
        assert!(backup2.is_file(), "second rotated backup should exist");
        assert!(
            !backup3.exists(),
            "backups beyond max_backups must not exist"
        );

        let mut all_text = String::new();
        for path in [&active, &backup1, &backup2] {
            let content = fs::read_to_string(path).unwrap();
            assert!(
                content.len() <= 160,
                "log file {} exceeded bounded size: {} bytes",
                path.display(),
                content.len()
            );
            all_text.push_str(&content);
        }
        assert!(
            all_text.contains("postgres://neondojo:***@127.0.0.1:54329/neondojo"),
            "expected redacted URI in logs:\n{all_text}"
        );
        assert!(
            !all_text.contains("secret_pw_"),
            "raw password leaked into log files:\n{all_text}"
        );
    }
}
