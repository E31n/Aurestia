//! What a failed download tells the user, in a full sentence.

use au_contracts::error::{CoreError, ErrorCode};
use au_ui_kit::t;
use gpui_kit::SharedString;

/// The reason a download failed, chosen by the error code. The message is for logs.
pub(super) fn error_sentence(error: Option<&CoreError>) -> SharedString {
    match error.map(|error| &error.code) {
        Some(ErrorCode::Offline) => t!("downloads.error-offline"),
        Some(ErrorCode::Timeout) => t!("downloads.error-timeout"),
        Some(ErrorCode::Unauthorized) => t!("downloads.error-unauthorized"),
        Some(ErrorCode::PermissionDenied) => t!("downloads.error-permission-denied"),
        Some(ErrorCode::NotFound) => t!("downloads.error-not-found"),
        Some(ErrorCode::Unsupported) => t!("downloads.error-unsupported"),
        Some(ErrorCode::RateLimited { .. }) => t!("downloads.error-rate-limited"),
        Some(ErrorCode::Conflict) => t!("downloads.error-conflict"),
        Some(ErrorCode::InvalidInput) => t!("downloads.error-invalid-input"),
        Some(ErrorCode::MediaUnplayable) => t!("downloads.error-unplayable"),
        Some(ErrorCode::DeviceUnavailable) => t!("downloads.error-device"),
        Some(ErrorCode::StorageFull) => t!("downloads.error-storage-full"),
        Some(ErrorCode::Corrupt) => t!("downloads.error-corrupt"),
        Some(ErrorCode::Internal) => t!("downloads.error-internal"),
        Some(ErrorCode::Cancelled) => t!("downloads.error-cancelled"),
        Some(ErrorCode::Certificate { .. }) => t!("downloads.error-certificate"),
        Some(ErrorCode::BlockedByBrowser) => t!("downloads.error-blocked"),
        _ => t!("downloads.error-other"),
    }
}
