//! The one error type that crosses borders.

use serde::{Deserialize, Serialize};

use crate::ids::SourceId;

/// `message` is for logs and never holds a password, a URL's query or the full path of a user's file. Screens show a
/// translated text chosen by `code`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[error("{code:?}: {message}")]
#[serde(rename_all = "camelCase")]
pub struct CoreError {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
    // `r#`, else `thiserror` takes it for the error behind this one
    pub r#source: Option<SourceId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum ErrorCode {
    Offline,
    Timeout,
    Unauthorized,
    PermissionDenied,
    NotFound,
    Unsupported,
    RateLimited {
        retry_after_ms: Option<u64>,
    },
    Conflict,
    InvalidInput,
    MediaUnplayable,
    DeviceUnavailable,
    StorageFull,
    Corrupt,
    Internal,
    /// Stopped on purpose. Never shown.
    Cancelled,
    /// Unknown or self-signed.
    Certificate {
        sha256: String,
    },
    /// CORS, or an insecure address inside a secure page.
    BlockedByBrowser,
}

impl CoreError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        let retryable = matches!(
            code,
            ErrorCode::Offline | ErrorCode::Timeout | ErrorCode::RateLimited { .. }
        );
        Self {
            code,
            message: message.into(),
            retryable,
            source: None,
        }
    }

    /// The source it happened with.
    pub fn from_source(mut self, source: SourceId) -> Self {
        self.source = Some(source);
        self
    }
}
