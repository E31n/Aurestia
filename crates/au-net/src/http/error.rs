//! Status mapping and retry decisions in one place.

use au_contracts::error::{CoreError, ErrorCode};

/// Longest `Retry-After` wait we honor. A server cannot park a request forever.
const MAX_RETRY_AFTER_MS: u64 = 60_000;
const RETRY_BASE_MS: u64 = 250;
const RETRY_MAX_MS: u64 = 4_000;

/// Maps an HTTP status to the app's error. `None` means a successful answer (`2xx` or `304 Not Modified`).
pub fn status_error(status: u16, retry_after_ms: Option<u64>) -> Option<CoreError> {
    if (200..=299).contains(&status) || status == 304 {
        return None;
    }
    let code = match status {
        401 => ErrorCode::Unauthorized,
        402 | 403 | 407 | 451 => ErrorCode::PermissionDenied,
        404 | 410 => ErrorCode::NotFound,
        408 | 504 => ErrorCode::Timeout,
        409 | 412 => ErrorCode::Conflict,
        429 => ErrorCode::RateLimited { retry_after_ms },
        501 | 505 => ErrorCode::Unsupported,
        502 | 503 => ErrorCode::Offline,
        500..=599 => ErrorCode::Internal,
        _ => ErrorCode::InvalidInput,
    };
    Some(CoreError::new(code, format!("server answered with HTTP {status}")))
}

/// Whether a status is worth another attempt for a safe request.
pub(super) fn is_retryable_status(status: u16) -> bool {
    matches!(status, 408 | 429 | 502 | 503 | 504)
}

/// Pause before another attempt. `Retry-After` wins when present; otherwise pauses grow.
pub fn retry_delay_ms(attempt: u32, retry_after_ms: Option<u64>) -> u64 {
    if let Some(ms) = retry_after_ms {
        return ms.min(MAX_RETRY_AFTER_MS);
    }
    RETRY_BASE_MS
        .saturating_mul(1u64 << attempt.min(5))
        .min(RETRY_MAX_MS)
}
