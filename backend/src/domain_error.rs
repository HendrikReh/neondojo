//! The errors of the backend's services and of [`crate::facade::BackendFacade`].

use crate::configuration::ConfigurationIssue;
use serde::Serialize;
use std::fmt;

/// What kind of problem a [`DomainError`] reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    BadRequest,
    Forbidden,
    NotFound,
    MethodNotAllowed,
    RequestTimeout,
    Conflict,
    PayloadTooLarge,
    UnsupportedMediaType,
    UnprocessableEntity,
    TooManyRequests,
    ServiceUnavailable,
    GatewayTimeout,
    Internal,
}

/// What went wrong, in words and, where a caller needs it, as data.
#[derive(Debug, Serialize)]
pub struct ErrorBody {
    pub error: String,
    /// A stable identifier of the problem, where the operation defines one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// The configuration values that caused the error.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issues: Option<Vec<ConfigurationIssue>>,
}
impl<T: Into<String>> From<T> for ErrorBody {
    fn from(error: T) -> Self {
        Self {
            error: error.into(),
            code: None,
            issues: None,
        }
    }
}

/// Structured error returned by backend services.
#[derive(Debug)]
pub struct DomainError {
    pub kind: ErrorKind,
    pub body: ErrorBody,
}

impl DomainError {
    pub fn new(kind: ErrorKind, body: impl Into<ErrorBody>) -> Self {
        Self {
            kind,
            body: body.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::UnprocessableEntity, message.into())
    }

    pub fn missing() -> Self {
        Self::new(ErrorKind::NotFound, "Not found")
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Conflict, message.into())
    }

    pub fn restore_in_progress() -> Self {
        Self::new(
            ErrorKind::ServiceUnavailable,
            "Database restoration is in progress",
        )
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::ServiceUnavailable, message.into())
    }

    pub fn too_many_requests(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::TooManyRequests, message.into())
    }

    pub fn payload_too_large(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::PayloadTooLarge, message.into())
    }
}

pub(crate) type DomainResult<T> = Result<T, DomainError>;

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(code) = &self.body.code {
            write!(f, "[{code}] {}", self.body.error)
        } else {
            f.write_str(&self.body.error)
        }
    }
}

impl std::error::Error for DomainError {}

impl From<crate::configuration::ConfigurationError> for DomainError {
    fn from(error: crate::configuration::ConfigurationError) -> Self {
        Self::new(error.0, error.1)
    }
}

impl From<anyhow::Error> for DomainError {
    fn from(error: anyhow::Error) -> Self {
        tracing::error!(error = ?error, "Service call failed");
        Self::new(
            ErrorKind::Internal,
            "Internal server error; see backend log",
        )
    }
}

impl From<rusqlite::Error> for DomainError {
    fn from(error: rusqlite::Error) -> Self {
        anyhow::Error::from(error).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_the_code_before_the_message() {
        let mut error = DomainError::conflict("stale revision");
        assert_eq!(error.to_string(), "stale revision");
        error.body.code = Some("revision_conflict".into());
        assert_eq!(error.to_string(), "[revision_conflict] stale revision");
    }

    #[test]
    fn unexpected_errors_hide_their_details() {
        let error = DomainError::from(anyhow::anyhow!("disk I/O error in /private/library"));
        assert_eq!(error.kind, ErrorKind::Internal);
        assert_eq!(error.body.error, "Internal server error; see backend log");
    }
}
