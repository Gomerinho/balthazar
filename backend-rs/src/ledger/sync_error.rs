//! The one failure of a sync, whatever the connector, and what a sync job can end with.

use std::future::Future;
use std::panic::AssertUnwindSafe;

use futures::FutureExt;
use http::StatusCode;

use crate::error::AppError;
use crate::ledger::sidecar::SidecarErrorCode;

/// What went wrong, for the log and for a caller that has to act on it. The code stays apart: it is
/// what the frontend reads, and it is coarser (UPSTREAM_UNAVAILABLE also covers malformed data).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncErrorKind {
    /// No usable answer: unreachable, too slow, or an outage of the provider. `transient` when the
    /// transport saw proof of a passing outage, which the daily run tries once more.
    Network {
        transient: bool,
    },
    RateLimited,
    /// An answer that cannot be read, or lacks what the provider always sent.
    FormatChanged,
    /// Only a new sign-in, consent or token helps.
    SessionExpired,
    /// The provider answered, and said no.
    Refused,
    /// Anything else, a failure of this app or a choice of the member included.
    Other,
}

impl SyncErrorKind {
    pub const NETWORK: Self = Self::Network { transient: false };

    /// What an error status says when the provider gives nothing more precise.
    pub fn of_status(status: u16) -> Self {
        match status {
            429 => Self::RateLimited,
            400..=499 => Self::Refused,
            500.. => Self::NETWORK,
            _ => Self::FormatChanged,
        }
    }

    fn of_code(code: &str) -> Self {
        match code {
            "RATE_LIMITED" => Self::RateLimited,
            "UPSTREAM_FORMAT_CHANGED" => Self::FormatChanged,
            "SESSION_EXPIRED" | "INVALID_SESSION_STATE" => Self::SessionExpired,
            "INVALID_CREDENTIALS" | "INVALID_OTP" | "MFA_INVALID" => Self::Refused,
            _ => Self::Other,
        }
    }
}

/// SyncException, for every connector: a message for the member and an optional stable code,
/// rendered as a 422. Displays as what the logs may say.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", .logged.as_ref().unwrap_or(.message))]
pub struct SyncError {
    pub message: String,
    /// What the logs say instead, when `message` quotes the bank's answer.
    logged: Option<String>,
    code: Option<String>,
    pub kind: SyncErrorKind,
}

impl SyncError {
    pub fn new(code: SidecarErrorCode, message: impl Into<String>) -> Self {
        Self::with_code(code.as_str(), message)
    }

    pub fn with_code(code: impl Into<String>, message: impl Into<String>) -> Self {
        let code = code.into();
        Self {
            kind: SyncErrorKind::of_code(&code),
            code: Some(code),
            ..Self::uncoded(message)
        }
    }

    pub fn uncoded(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            logged: None,
            code: None,
            kind: SyncErrorKind::Other,
        }
    }

    #[must_use]
    pub fn kind(mut self, kind: SyncErrorKind) -> Self {
        self.kind = kind;
        self
    }

    #[must_use]
    pub fn logged(mut self, text: impl Into<String>) -> Self {
        self.logged = Some(text.into());
        self
    }

    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }
}

impl From<SyncError> for AppError {
    fn from(error: SyncError) -> Self {
        tracing::warn!("Sync error ({:?}): {error}", error.kind);
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        match error.code {
            Some(code) => AppError::coded(status, code, error.message),
            None => AppError::status(status, error.message),
        }
    }
}

/// How a sync job or a step of it failed: a SyncException, a database error, or anything else.
#[derive(Debug, thiserror::Error)]
pub enum JobError {
    #[error(transparent)]
    Sync(#[from] SyncError),
    #[error("database error: {0}")]
    Db(#[from] crate::db::Error),
    #[error(transparent)]
    App(#[from] AppError),
}

impl JobError {
    /// The failure for a log line that may not quote it.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Sync(_) => "SyncException",
            Self::Db(_) | Self::App(AppError::Db(_)) => "DataAccessException",
            Self::App(_) => "RuntimeException",
        }
    }

    /// Runs the body of a background job. A panic becomes the job's error, as an uncaught
    /// exception did in Java: the caller then records the terminal state, where an unwound
    /// task would leave the session RUNNING until the next restart.
    pub async fn caught<T>(body: impl Future<Output = Result<T, JobError>>) -> Result<T, JobError> {
        AssertUnwindSafe(body)
            .catch_unwind()
            .await
            .unwrap_or_else(|_| Err(AppError::Internal("the job panicked".into()).into()))
    }
}

impl From<crate::crypto::CryptoError> for JobError {
    fn from(error: crate::crypto::CryptoError) -> Self {
        JobError::App(error.into())
    }
}

impl From<JobError> for AppError {
    fn from(error: JobError) -> Self {
        match error {
            JobError::Sync(sync) => sync.into(),
            JobError::Db(db) => db.into(),
            JobError::App(app) => app,
        }
    }
}

pub type JobResult<T> = Result<T, JobError>;
